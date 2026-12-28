// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as contextMenu from '../contextMenu';
import type { FileAt, FileEntry } from '../types';
import { drawerOf } from '../terminals';
import { ItemAt, PICTURES_AT_ONCE, PicturesFrom } from './awayPictures';
import { ImagesFrom } from './DescriptionEditor';
import { WindowReport, type Report } from '../report';
import { FileTerminalSession } from './fileActions';
import { Markdown } from './Markdown';
import { GROWS_ITSELF, SentFiles } from './SentFiles';

if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

function mount(node: React.ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(node));
  return {
    el,
    unmount: () => {
      act(() => root.unmount());
      el.remove();
    },
  };
}

/** What the app says of files here: each path's text, or null for a file that isn't text. */
function filesHere(files: Record<string, string | null>, more: Partial<FileEntry> = {}) {
  const entry = (path: string): FileEntry | null => (path in files ? { path, shown: path, name: path.slice(path.lastIndexOf('/') + 1), kind: 'file', size: files[path]?.length ?? 9, changed: 1, ...more } : null);
  engine.answer('file_look', (args: Record<string, unknown>) => (args.files as FileAt[]).map((at) => entry(at.path)));
  engine.answer('file_text', (args: Record<string, unknown>) => {
    const text = files[args.path as string];
    return text == null ? { kind: 'binary' } : { kind: 'text', text, clipped: false };
  });
}
const preview = () => document.body.querySelector('.ca-dialog.ca-fileview');
const titleOf = (el: Element | null | undefined) => el?.querySelector('.ca-fileview-title')?.textContent;
const closeIt = () => act(() => preview()!.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click());

describe('local file links, images and Markdown previews', () => {
  it('opens a file:// link in the file preview, a document with its carousel and code at its #L line', async () => {
    const MD = '/Users/me/.gemini/antigravity-cli/brain/id/mocks.md';
    const RS = '/Users/me/projects/app/src/main.rs';
    const IMG_A = '/Users/me/.gemini/antigravity-cli/brain/id/light.png';
    const IMG_B = '/Users/me/.gemini/antigravity-cli/brain/id/dark.png';

    engine.answer('path_kinds', (args: Record<string, unknown>) => {
      const paths = args.paths as string[];
      return paths.map((p) => (p === MD || p === RS ? 'file' : null));
    });
    engine.answer('sent_files', (args: Record<string, unknown>) => (args.paths as string[]).map(() => 'here'));
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    filesHere({
      [MD]: ['# Mocks', '', '````carousel', `![Light mode](${IMG_A})`, '<!-- slide -->', `![Dark mode](${IMG_B})`, '````'].join('\n'),
      [RS]: Array.from({ length: 60 }, (_, i) => `let a${i + 1} = ${i};`).join('\n'),
    });

    const view = mount(
      <Markdown text={`See [mocks.md](file://${MD}), [main.rs](file://${RS}#L42), and [missing.md](file:///Users/me/gone.md).`} />,
    );
    await settle();
    await settle();

    // Existing files become links; missing files stay plain text.
    const links = [...view.el.querySelectorAll('a.ca-md-a')];
    expect(links.map((a) => a.textContent)).toEqual(['mocks.md', 'main.rs']);

    // One with a line shows it there, and Open in Zed goes on to it.
    act(() => links[1].dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
    await settle();
    await settle();
    expect(titleOf(preview())).toBe('main.rs');
    expect(preview()!.querySelector('.ca-fileview-ln.is-at code')?.textContent).toBe('let a42 = 41;');
    act(() => preview()!.querySelector<HTMLButtonElement>('button[aria-label="Open in Zed"]')!.click());
    await settle();
    expect(engine.sent('edit_file')).toEqual([{ path: RS, line: 42 }]);
    closeIt();

    // A Markdown document renders, its carousel too.
    act(() => links[0].dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
    await settle();
    await settle();
    const dlg = preview();
    expect(titleOf(dlg)).toBe('mocks.md');
    expect(dlg?.querySelector('.ca-md-carousel-head')?.textContent).toContain('Slide 1 of 2');
    expect(dlg?.querySelector('.ca-md-carousel img')?.getAttribute('alt')).toBe('Light mode');

    // Advancing the carousel switches to slide 2.
    const next = dlg?.querySelector('button[aria-label="Next slide"]') as HTMLButtonElement;
    act(() => next.click());
    await settle();
    await settle();
    expect(dlg?.querySelector('.ca-md-carousel-head')?.textContent).toContain('Slide 2 of 2');
    expect(dlg?.querySelector('.ca-md-carousel img')?.getAttribute('alt')).toBe('Dark mode');

    view.unmount();
  });

  it('gates macOS-protected local images behind a Show image button, and hides local images on remote sessions', async () => {
    const PROTECTED = '/Users/me/Desktop/shot.png';
    engine.answer('sent_files', (args: Record<string, unknown>) => (args.paths as string[]).map((p) => (p === PROTECTED ? 'asksFirst' : 'here')));

    const local = mount(<Markdown text={`![Desktop shot](${PROTECTED})`} />);
    await settle();
    await settle();
    expect(local.el.querySelector('img')).toBeNull();
    const show = local.el.querySelector('.ca-md-img-ask button') as HTMLButtonElement;
    expect(show.textContent).toContain('Show image');

    act(() => show.click());
    await settle();
    expect(local.el.querySelector('img')?.getAttribute('alt')).toBe('Desktop shot');
    local.unmount();

    const remote = mount(
      <ImagesFrom.Provider value="mac2">
        <Markdown text={`![Desktop shot](${PROTECTED})`} />
      </ImagesFrom.Provider>,
    );
    await settle();
    expect(remote.el.querySelector('img')).toBeNull();
    expect(remote.el.textContent).toContain('on the session’s machine');
    remote.unmount();
  });

  it('shows a picture a session on another machine shows, from there, and says why one did not come', async () => {
    const KEY = '@mac2:codex:codex:northwind-1';
    const SHOT = '/Users/me/Library/Application Support/Codealong/files/Team-Channel.png';
    const GONE = '/tmp/kestrel/gone.png';
    const KEPT = '0123456789abcdef.png';
    let tries = 0;
    engine.answer('session_picture', (args: Record<string, unknown>) => {
      if (args.path === SHOT) return KEPT;
      if (++tries === 1) throw new Error('gone.png is gone from the machine it was on.');
      return 'fedcba9876543210.png';
    });

    const view = mount(
      <ImagesFrom.Provider value="mac2">
        <PicturesFrom.Provider value={KEY}>
          <ItemAt.Provider value={{ cursor: 4096, n: 2 }}>
            <Markdown text={`![Team channel](<${SHOT}>)\n\n![Gone](${GONE})`} />
          </ItemAt.Provider>
        </PicturesFrom.Provider>
      </ImagesFrom.Provider>,
    );
    await settle();
    await settle();
    // Asked of the session by where the reply is and the path it writes.
    expect(engine.sent('session_picture')).toEqual([
      { key: KEY, cursor: 4096, n: 2, path: SHOT },
      { key: KEY, cursor: 4096, n: 2, path: GONE },
    ]);
    const shot = view.el.querySelector('.ca-md-img img') as HTMLImageElement;
    expect(shot.getAttribute('alt')).toBe('Team channel');
    expect(shot.getAttribute('src')).toContain(KEPT);
    expect(view.el.querySelector('.ca-md-img-cap')?.textContent).toBe('Team channel');
    expect(view.el.textContent).toContain('Gone · gone.png is gone from the machine it was on.');

    act(() => (view.el.querySelector('.ca-desc-noimg .ca-linkbtn') as HTMLButtonElement).click());
    await settle();
    await settle();
    expect(view.el.querySelectorAll('.ca-md-img img')).toHaveLength(2);
    expect(view.el.querySelector('.ca-desc-noimg')).toBeNull();
    view.unmount();

    // Outside a conversation that says where it is, it's named as on the session's machine.
    const named = mount(
      <ImagesFrom.Provider value="mac2">
        <PicturesFrom.Provider value={KEY}>
          <Markdown text={`![Team channel](<${SHOT}>)`} />
        </PicturesFrom.Provider>
      </ImagesFrom.Provider>,
    );
    await settle();
    expect(named.el.querySelector('img')).toBeNull();
    expect(named.el.textContent).toContain('Team channel · on the session’s machine');
    expect(engine.sent('session_picture')).toHaveLength(3);
    named.unmount();
  });

  it('has a picture tell the conversation what it grew by, from whenever it shows, and the conversation not count its load again', async () => {
    const watched: Element[] = [];
    vi.stubGlobal(
      'ResizeObserver',
      class {
        observe(el: Element) {
          watched.push(el);
        }
        unobserve() {}
        disconnect() {}
      },
    );
    try {
      const SHOT = '/tmp/kestrel/after.png';
      engine.answer('sent_files', (args: Record<string, unknown>) => (args.paths as string[]).map(() => 'here'));
      engine.answer('session_picture', () => 'abcdef0123456789.png');
      // A picture here shows only once the app has said it's there, after the first render.
      const view = mount(
        <>
          <Markdown text={`![After](${SHOT})`} />
          <ImagesFrom.Provider value="mac2">
            <PicturesFrom.Provider value="@mac2:codex:codex:kestrel-2">
              <ItemAt.Provider value={{ cursor: 12, n: 0 }}>
                <Markdown text="![Before](/tmp/kestrel/before.png)" />
              </ItemAt.Provider>
            </PicturesFrom.Provider>
          </ImagesFrom.Provider>
        </>,
      );
      await settle();
      await settle();
      const blocks = [...view.el.querySelectorAll('.ca-md-img')];
      expect(blocks).toHaveLength(2);
      expect(blocks.every((b) => watched.includes(b))).toBe(true);
      // So the conversation's own count of a load passes over both.
      expect([...view.el.querySelectorAll('img')].every((img) => img.closest(GROWS_ITSELF))).toBe(true);
      view.unmount();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('asks a machine for two pictures at a time, the rest as those come', async () => {
    const KEY = '@mac3:codex:codex:atlas-7';
    const waiting: (() => void)[] = [];
    engine.answer('session_picture', (args: Record<string, unknown>) => new Promise((resolve) => waiting.push(() => resolve(`${String(args.path).slice(-5, -4)}000000000000000.png`))));
    const md = [1, 2, 3, 4, 5].map((i) => `![Shot ${i}](/tmp/atlas/shot${i}.png)`).join('\n\n');

    const view = mount(
      <ImagesFrom.Provider value="mac3">
        <PicturesFrom.Provider value={KEY}>
          <ItemAt.Provider value={{ cursor: 900, n: 0 }}>
            <Markdown text={md} />
          </ItemAt.Provider>
        </PicturesFrom.Provider>
      </ImagesFrom.Provider>,
    );
    await settle();
    expect(engine.sent('session_picture')).toHaveLength(PICTURES_AT_ONCE);
    for (let shown = 1; shown <= 5; shown++) {
      act(() => waiting.shift()!());
      await settle();
      await settle();
      expect(view.el.querySelectorAll('.ca-md-img img')).toHaveLength(shown);
      expect(engine.sent('session_picture')).toHaveLength(Math.min(5, shown + PICTURES_AT_ONCE));
      expect(waiting.length).toBeLessThanOrEqual(PICTURES_AT_ONCE);
    }
    view.unmount();
  });

  it('copies a picture as a picture from its right-click: one an agent wrote, sent or you pasted', async () => {
    const LOCAL = '/Users/me/projects/atlas/shot.png';
    const SENT = '/Users/me/projects/atlas/sent.jpg';
    const KEPT = '0123456789abcdef.png';
    engine.answer('sent_files', (args: Record<string, unknown>) => (args.paths as string[]).map(() => 'here'));
    filesHere({ [SENT]: null });
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    engine.answer('your_terminal', () => ({ id: 'codealong', name: 'Codealong' }));
    let shown: contextMenu.MenuSpec = [];
    const spy = vi.spyOn(contextMenu, 'showContextMenu').mockImplementation(async (spec) => {
      shown = spec;
    });
    const labels = () => shown.map((i) => (i === 'separator' ? '-' : i.label));
    const pick = (label: string) => shown.find((i): i is contextMenu.MenuAction => i !== 'separator' && !('items' in i) && i.label === label)!.run();
    const message = vi.fn();
    const rightClick = (el: Element) => act(() => el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));

    try {
      // The pictures' own menus, not the message's they're in.
      const view = mount(
        <div onContextMenu={message}>
          <Markdown text={`![shot](${LOCAL})\n\n![pasted](images/${KEPT})`} />
          <SentFiles sent={{ files: [SENT], caption: '' }} cursor={3} n={0} at={0} />
        </div>,
      );
      await settle();
      await settle();
      const [local, kept, sent] = ['.ca-md-img .ca-desc-img', '.ca-desc-img:not(.ca-md-img .ca-desc-img)', '.ca-present-shot'].map((q) => view.el.querySelector(q)!);

      rightClick(local);
      await settle();
      expect(labels()).toEqual(['Preview', 'Open', 'Open in Zed', 'Reveal in Finder', '-', 'New terminal in Codealong', '-', 'Copy image', 'Copy path']);
      pick('Copy image');
      rightClick(sent);
      await settle();
      expect(labels()).toContain('Copy image');
      pick('Copy image');
      rightClick(kept);
      await settle();
      expect(labels()).toEqual(['Open', '-', 'Copy image']);
      pick('Copy image');
      await settle();
      expect(engine.sent('copy_image')).toEqual([{ path: LOCAL }, { path: SENT }, { path: `images/${KEPT}` }]);
      expect(message).not.toHaveBeenCalled();

      // A copy that fails says why beside the picture.
      engine.answer('copy_image', () => {
        throw new Error('The clipboard didn’t take the picture.');
      });
      rightClick(kept);
      await settle();
      pick('Copy image');
      await settle();
      expect(view.el.querySelector('.ca-md-file-why')?.textContent).toBe('The clipboard didn’t take the picture.');
      view.unmount();
    } finally {
      spy.mockRestore();
    }
  });

  it('offers Codealong and external terminal options when right-clicking a file or folder path', async () => {
    const FOLDER = '~/projects/atlas';
    const FILE = '/Users/me/projects/atlas/README.md';
    engine.answer('path_kinds', (args: Record<string, unknown>) =>
      (args.paths as string[]).map((p) => (p === FOLDER ? 'folder' : p === FILE ? 'file' : null)),
    );
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    engine.answer('your_terminal', () => ({ id: 'rex', name: 'Rex' }));
    engine.answer('terminal_open', (args: Record<string, unknown>) => ({
      id: 't-new',
      session: args.key,
      title: '',
      shell: 'zsh',
      folder: args.folder,
      startedAt: 1,
      running: true,
    }));

    let shown: contextMenu.MenuSpec = [];
    const spy = vi.spyOn(contextMenu, 'showContextMenu').mockImplementation(async (spec) => {
      shown = spec;
    });
    const labels = () => shown.map((i) => (i === 'separator' ? '-' : i.label));
    const pick = (label: string) => {
      const item = shown.find((i): i is contextMenu.MenuAction => i !== 'separator' && !('items' in i) && i.label === label);
      expect(item, `menu item ${label}`).toBeDefined();
      item!.run();
    };

    try {
      // Inside a session panel: Codealong opens in the session's drawer; Rex opens via terminal_file.
      const inSession = mount(
        <FileTerminalSession.Provider value="claude:claude:s1">
          <Markdown text={`Open \`${FOLDER}\` or \`${FILE}\`.`} />
        </FileTerminalSession.Provider>,
      );
      await settle();
      await settle();

      const codes = [...inSession.el.querySelectorAll('.ca-ic-path')];
      expect(codes).toHaveLength(2);

      act(() => codes[0].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      await settle();
      expect(labels()).toEqual(['Look inside', 'Open in Zed', 'Reveal in Finder', '-', 'New terminal in Codealong', 'Open in Rex', '-', 'Copy path']);
      pick('New terminal in Codealong');
      await settle();
      expect(engine.sent('terminal_open')[0]).toMatchObject({ key: 'claude:claude:s1', folder: FOLDER });
      expect(drawerOf('claude:claude:s1')).toMatchObject({ open: true, active: 't-new' });
      pick('Open in Rex');
      await settle();
      expect(engine.sent('terminal_file')).toEqual([{ path: FOLDER }]);

      act(() => codes[1].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      await settle();
      expect(labels()).toEqual(['Preview', 'Open', 'Open in Zed', 'Reveal in Finder', '-', 'New terminal in Codealong', 'Open folder in Rex', '-', 'Copy path']);
      pick('Open folder in Rex');
      await settle();
      expect(engine.sent('terminal_file')).toEqual([{ path: FOLDER }, { path: FILE }]);
      inSession.unmount();

      // Outside a session, Codealong opens a standalone terminal (key: '') and deduplicates when terminal is codealong.
      engine.answer('your_terminal', () => ({ id: 'codealong', name: 'Codealong' }));
      const outside = mount(<Markdown text={`See \`${FOLDER}\`.`} />);
      await settle();
      await settle();
      const folderCode = outside.el.querySelector('.ca-ic-path')!;
      act(() => folderCode.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      await settle();
      expect(labels()).toEqual(['Look inside', 'Open in Zed', 'Reveal in Finder', '-', 'New terminal in Codealong', '-', 'Copy path']);
      pick('New terminal in Codealong');
      await settle();
      expect(engine.sent('terminal_open')[1]).toMatchObject({ key: '', folder: FOLDER });
      outside.unmount();
    } finally {
      spy.mockRestore();
    }
  });

  it('renders angle-bracket and bare local file Markdown links (including spaces, bold, and tables) and previews them on click', async () => {
    const BRIEF = '/Users/me/Library/Application Support/Codealong/files/northwind-demo/brief (final).pdf';
    const ZIP = '/Users/me/Library/Application Support/Codealong/files/northwind-demo/datasets.zip';
    const DOC = '~/projects/northwind/guide.md';
    const PAGE = '/Users/me/projects/northwind/app/(auth)/page.tsx';
    const PREFIX = '/tmp/report';

    engine.answer('path_kinds', (args: Record<string, unknown>) =>
      (args.paths as string[]).map((p) => (p === BRIEF || p === ZIP || p === DOC || p === PAGE || p === PREFIX ? 'file' : null)),
    );
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    engine.answer('open_file', () => null);
    engine.answer('edit_file', () => null);
    engine.answer('file_pdf', () => new Promise(() => {}));
    filesHere({ [BRIEF]: null, [ZIP]: null, [PAGE]: 'export default 1;', [DOC]: '# Guide\n\nHello.' });

    const md = [
      `**[View the side-by-side comparison](<${BRIEF}>)**`,
      `[Download both datasets](<${ZIP}> "Datasets (v2)")`,
      `[Auth page](${PAGE}#L10)`,
      `[Unquoted space](${PREFIX} draft.pdf)`,
      '',
      '| File | Link |',
      '| --- | --- |',
      `| Guide | [Read guide](${DOC}) |`,
      '| Missing | [Gone](</Users/me/Library/Application Support/Codealong/files/missing.pdf>) |',
    ].join('\n');

    const view = mount(<Markdown text={md} />);
    await settle();
    await settle();

    const links = [...view.el.querySelectorAll('a.ca-md-a')];
    expect(links.map((a) => a.textContent)).toEqual(['View the side-by-side comparison', 'Download both datasets', 'Auth page', 'Read guide']);
    // Bold wraps the first link, and the unquoted-space / missing links stay plain text.
    expect(links[0].closest('strong')).not.toBeNull();
    expect(view.el.textContent).toContain('Gone');
    expect(view.el.textContent).toContain(`[Unquoted space](${PREFIX} draft.pdf)`);

    const click = async (link: Element) => {
      act(() => link.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
      await settle();
      await settle();
      return titleOf(preview());
    };
    // A PDF opens in the PDF preview; one Codealong can't show says so, and opens in its app from there.
    expect(await click(links[0])).toBe('brief (final).pdf');
    expect(preview()!.querySelector('.ca-fileview-stage.is-pdf')).not.toBeNull();
    expect(engine.sent('file_pdf')).toEqual([{ path: BRIEF, asked: false }]);
    closeIt();
    expect(await click(links[1])).toBe('datasets.zip');
    expect(preview()!.querySelector('.ca-fileview-note')?.textContent).toContain('Codealong can’t show archives. Open it in an app that can.');
    act(() => preview()!.querySelector<HTMLButtonElement>('.ca-fileview-acts button')!.click());
    await settle();
    expect(engine.sent('open_file')).toEqual([{ path: ZIP }]);
    closeIt();
    // Balanced parentheses in a bare path are the path's.
    expect(await click(links[2])).toBe('page.tsx');
    closeIt();
    expect(await click(links[3])).toBe('guide.md');
    expect(preview()!.querySelector('.ca-fileview-doc')?.textContent).toContain('Hello.');

    view.unmount();
  });

  it("says why a file won't open as the window says it, and beside the link only where the window gives no way", async () => {
    const PLAN = '/Users/me/Library/Application Support/Codealong/files/northwind-demo/plan and mocks.pdf';
    const SLOW = "The app for plan and mocks.pdf didn't answer in time; the file may still open.";
    engine.answer('path_kinds', (args: Record<string, unknown>) => (args.paths as string[]).map((p) => (p === PLAN ? 'file' : null)));
    engine.answer('open_file', () => {
      throw new Error(SLOW);
    });
    engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
    engine.answer('your_terminal', () => ({ id: 'codealong', name: 'Codealong' }));
    const spy = vi.spyOn(contextMenu, 'showContextMenu').mockImplementation(async (spec) => {
      spec.find((i): i is contextMenu.MenuAction => i !== 'separator' && !('items' in i) && i.label === 'Open')!.run();
    });
    const click = async (el: HTMLElement) => {
      const link = el.querySelector('a.ca-md-a');
      expect(link?.textContent).toBe('Plan and mocks');
      act(() => link?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      await settle();
      await settle();
    };
    const md = `See [Plan and mocks](<${PLAN}>) for the release criteria.`;

    // In a window that gives its way (the main window's toasts), it goes there, and the agent's
    // sentence around the link stays as it wrote it.
    const errors: string[] = [];
    const report: Report = { error: (m) => errors.push(m), info: () => {} };
    const inWindow = mount(
      <WindowReport.Provider value={report}>
        <Markdown text={md} />
      </WindowReport.Provider>,
    );
    await settle();
    await settle();
    await click(inWindow.el);
    expect(errors).toEqual([SLOW]);
    expect(inWindow.el.querySelector('.ca-md-file-why')).toBeNull();
    expect(inWindow.el.textContent).toBe('See Plan and mocks for the release criteria.');
    inWindow.unmount();

    // With none, it's said beside the link.
    const alone = mount(<Markdown text={md} />);
    await settle();
    await settle();
    await click(alone.el);
    expect(alone.el.querySelector('.ca-md-file-why')?.textContent).toBe(SLOW);
    alone.unmount();
    spy.mockRestore();
  });
});
