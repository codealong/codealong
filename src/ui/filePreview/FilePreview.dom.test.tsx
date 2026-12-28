// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, keyOf, settle } from '../../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { DWELL_MS } from '../../history';
import type { FileAt, FileBundle, FileEntry, FolderList, FolderTree } from '../../types';
import { ImagesFrom } from '../DescriptionEditor';
import { Markdown } from '../Markdown';
import { SentFiles } from '../SentFiles';
import { ItemAt, PicturesFrom } from '../awayPictures';
import { pictureFrom } from '../../teammates';
import { NamesAt, useFilesFrom } from './filesHere';
import { FilesChip, SessionFilesHost } from './SessionFiles';

const file = (path: string, more: Partial<FileEntry> = {}): FileEntry => ({ path, shown: path, name: path.slice(path.lastIndexOf('/') + 1), kind: 'file', size: 2_100_000, changed: 5, ...more });
const DIR = '/Users/sam/projects/northwind';
const HERO = file(`${DIR}/hero.png`);
const STUDIO = file(`${DIR}/studio.png`);
const VIEWS = file(`${DIR}/eye-level`, { kind: 'folder', holds: { images: 2, others: 1, bytes: 4_200_000, peek: ['01-entry.png', '02-desks.png'], names: ['01-entry.png', '02-desks.png', 'cameras.json'] } });
const README = file(`${DIR}/README.md`, { size: 2100 });
const LOBBY = file('/Users/sam/Documents/lobby.png', { protected: true, shown: '~/Documents/lobby.png' });
const BUNDLES: FileBundle[] = [
  { cursor: 40, n: 1, at: 1_790_000_000_000, caption: 'The two views, and more at eye level', files: [HERO, STUDIO, VIEWS] },
  { cursor: 90, n: 0, at: 1_790_000_100_000, caption: 'What it’s built from', files: [README, LOBBY] },
];
const INSIDE = [file(`${DIR}/eye-level/cameras.json`, { size: 1200 }), file(`${DIR}/eye-level/01-entry.png`), file(`${DIR}/eye-level/02-desks.png`)];
const KEY = '@9f8e7d6c5b:claude:claude:northwind-1';
const MINI = { name: 'Kestrel mini', short: 'a1b2c3d4e5', color: 'teal' as const, online: true, lastSeen: null };
const TEXTS: Record<string, string> = { 'README.md': '# Views\n\n![Hero](hero.png)\n\nSizes are in `rooms.json`, and `gone.json` went.', 'cameras.json': '{\n  "eye": 1.55\n}\n' };

const nameOf = (at: FileAt) => (at.entry || at.asset || at.path).split('/').filter(Boolean).pop()!;
const folder = (more: Partial<FileEntry> = {}): FolderList => ({ folder: { ...VIEWS, ...more }, entries: INSIDE });

let root: Root;
let el: HTMLElement;
const roomy = vi.fn();

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  Element.prototype.scrollIntoView = roomy;
  el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  const known = [HERO, STUDIO, VIEWS, README, LOBBY, ...INSIDE, file(`${DIR}/rooms.json`, { size: 40 })];
  const look = (at: FileAt) => (/gone/.test(nameOf(at)) ? null : (known.find((f) => f.name === nameOf(at)) ?? null));
  engine.answer('session_files', () => ({ bundles: BUNDLES }));
  engine.answer('session_file_stat', (a: Record<string, unknown>) => (a.files as FileAt[]).map(look));
  engine.answer('file_look', (a: Record<string, unknown>) => (a.files as FileAt[]).map(look));
  engine.answer('path_kinds', (a: Record<string, unknown>) => (a.paths as string[]).map(() => 'file'));
  engine.answer('sent_files', (a: Record<string, unknown>) => (a.paths as string[]).map(() => 'here'));
  engine.answer('session_folder', () => folder());
  engine.answer('file_folder', () => folder());
  engine.answer('session_file_pull', (a: Record<string, unknown>) => ({ got: 9, size: 9, path: `/fetched/${nameOf(a.at as FileAt)}` }));
  engine.answer('file_text', (a: Record<string, unknown>) => ({ kind: 'text', text: TEXTS[(a.path as string).split('/').pop()!] ?? '', clipped: false }));
  engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
});
afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.unstubAllGlobals();
});

/** A session's panel, near enough: its files' host with a header's chip and a conversation. */
async function panel(device: typeof MINI | null, children: React.ReactNode = <FilesChip />, key = device ? KEY : 'claude:claude:northwind-1') {
  act(() =>
    root.render(
      <ImagesFrom.Provider value={device ? '9f8e7d6c5b' : null}>
        <SessionFilesHost sessionKey={key} device={device} folder={DIR} worktree={DIR} moved={1}>
          {children}
        </SessionFilesHost>
      </ImagesFrom.Provider>,
    ),
  );
  await settled();
}
const settled = async () => {
  for (let i = 0; i < 5; i++) await settle();
};
const dialog = () => document.querySelector<HTMLElement>('.ca-fileview')!;
const q = (sel: string) => dialog().querySelector<HTMLElement>(sel);
const title = () => q('.ca-fileview-title')?.textContent;
const foot = () => q('.ca-fileview-foot')?.textContent ?? '';
const tool = (label: string) => q(`button[aria-label="${label}"]`) as HTMLButtonElement | null;
const click = async (target: Element | null | undefined) => {
  act(() => target!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })));
  await settled();
};
const press = async (key: string, on: Element = dialog()) => {
  act(() => on.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
  await settled();
};
const rows = () => [...dialog().querySelectorAll('.ca-fileview-row .ca-midcut')].map((n) => n.textContent);
const row = (name: string) => [...dialog().querySelectorAll('.ca-fileview-pick')].find((r) => r.querySelector('.ca-midcut')?.textContent === name);

describe('the header’s files', () => {
  it('counts what the session presented, and opens the preview on its list', async () => {
    await panel(MINI);
    const chip = el.querySelector('.ca-fileschip')!;
    expect(chip.textContent).toBe('4 files, 1 folder');
    await click(chip);
    expect(title()).toBe('README.md');
    expect([...dialog().querySelectorAll('.ca-fileview-group > :first-child')].map((g) => g.textContent)).toEqual(['The two views, and more at eye level', 'What it’s built from']);
    expect(rows()).toEqual(['hero.png', 'studio.png', 'eye-level/', 'README.md', 'lobby.png']);
    expect(row('README.md')?.getAttribute('aria-current')).toBe('true');
    expect(q('.ca-devbadge')?.textContent).toBe('Kestrel mini');
    // What the document names is asked for as named by it.
    const looked = engine.sent('session_file_stat').flatMap((a) => (a as { files: FileAt[] }).files);
    expect(looked).toContainEqual({ cursor: 90, n: 0, path: README.path, asset: 'rooms.json' });
  });

  it('isn’t there for a session that presented none, or that can’t say', async () => {
    engine.answer('session_files', () => ({ bundles: [] }));
    await panel(null);
    expect(el.querySelector('.ca-fileschip')).toBeNull();
    engine.answer('session_files', () => {
      throw new Error('Update Codealong on Kestrel mini.');
    });
    await panel(MINI, <FilesChip />, '@9f8e7d6c5b:claude:claude:northwind-2');
    expect(el.querySelector('.ca-fileschip')).toBeNull();
  });
});

describe('the file preview', () => {
  it('turns through the pictures with ← and →, and goes down the list with ↑ and ↓', async () => {
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('hero.png'));
    expect(title()).toBe('hero.png');
    expect(q('.ca-fileview-nth')?.textContent).toBe('1 / 5');
    await press('ArrowRight');
    expect([title(), q('.ca-fileview-nth')?.textContent]).toEqual(['studio.png', '2 / 5']);
    // Into the folder, which opens in the list as its picture shows.
    await press('ArrowRight');
    expect(title()).toBe('01-entry.png');
    expect(q('.ca-fileview-up')?.textContent).toBe('eye-level');
    expect(rows()).toContain('02-desks.png');
    await press('ArrowUp');
    expect(title()).toBe('cameras.json');
    await press('ArrowUp');
    expect(title()).toBe('eye-level/');
    expect(dialog().querySelectorAll('.ca-fileview-tile')).toHaveLength(2);
    expect(foot()).toContain('2 images, 1 file · 4.2 MB');
    // A file's own controls keep their arrows, and Escape closes it.
    await click(row('cameras.json'));
    await press('ArrowDown', q('input[type="checkbox"]')!);
    expect(title()).toBe('cameras.json');
    await press('Escape');
    expect(document.querySelector('.ca-fileview')).toBeNull();
  });

  it('zooms a picture with ⌘-scroll about the pointer, and out again to fit', async () => {
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('hero.png'));
    // A stage 800 by 600 with a picture of 1600 by 1200 in it, laid out as the browser would.
    const [stage, pic] = [q('.ca-fileview-stage')!, q('.ca-fileview-pic') as HTMLImageElement];
    const box = (left: number, top: number, width: number, height: number) => ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) });
    Object.defineProperties(stage, { offsetWidth: { value: 800 }, offsetHeight: { value: 600 } });
    Object.defineProperties(pic, { naturalWidth: { value: 1600 }, naturalHeight: { value: 1200 } });
    q('.ca-fileview-frame')!.getBoundingClientRect = stage.getBoundingClientRect = () => box(100, 50, 800, 600);
    pic.getBoundingClientRect = () => {
      const w = parseFloat(pic.style.width) || 800;
      return box(100 - stage.scrollLeft, 50 - stage.scrollTop, w, w * 0.75);
    };
    // Its load isn't heard first: it can be zoomed as soon as it shows.
    const wheel = (deltaY: number, metaKey: boolean) => {
      const e = new WheelEvent('wheel', { deltaY, metaKey, clientX: 700, clientY: 350, bubbles: true, cancelable: true });
      act(() => void pic.dispatchEvent(e));
      return e;
    };
    const size = () => [...dialog().querySelectorAll('.ca-fileview-ways [aria-checked="true"]')].map((b) => b.textContent).join();

    expect(wheel(-120, false).defaultPrevented).toBe(false);
    expect([size(), pic.style.width]).toEqual(['Fit', '']);
    // Twice as big: what was 600 along and 300 down is still there.
    expect(wheel(-Math.log(2) / 0.0025, true).defaultPrevented).toBe(true);
    expect([size(), parseFloat(pic.style.width)]).toEqual(['100%', expect.closeTo(1600)]);
    expect([stage.scrollLeft, stage.scrollTop]).toEqual([expect.closeTo(600), expect.closeTo(300)]);
    wheel(-Math.log(1.5) / 0.0025, true);
    expect([size(), foot().includes('150%')]).toEqual(['', true]);
    wheel(-10_000, true);
    expect(foot()).toContain('800%');
    wheel(10_000, true);
    expect([size(), pic.style.width]).toEqual(['Fit', '']);
  });

  it('keeps the local session’s folders and the page token for sibling images', async () => {
    const tour = file(`${DIR}/pages/tour.html`);
    engine.answer('session_files', () => ({ bundles: [{ cursor: 7, n: 0, at: 0, files: [tour] }] }));
    engine.answer('file_page', () => 'tok456');
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
    expect(engine.sent('file_page')).toEqual([{ path: tour.path, asked: false, from: { roots: [DIR] } }]);
    const url = q('iframe')!.getAttribute('src')!;
    expect(new URL('../renders/hero.webp', url).pathname).toBe('/tok456/renders/hero.webp');
  });

  it('shows text with its lines numbered, and a document rendered or as its source', async () => {
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
    // Its picture and the paths it names are found from it, and open here too.
    const names = q('.ca-fileview-doc')!;
    expect(names.querySelector('.ca-md-img img')?.getAttribute('alt')).toBe('Hero');
    expect([...names.querySelectorAll('.ca-ic-path')].map((c) => c.textContent)).toEqual(['rooms.json']);
    await click(dialog().querySelector('.ca-fileview-foot [role="radio"]:last-child'));
    expect(q('.ca-fileview-ln code')?.textContent).toBe('# Views');
    await click(row('eye-level/'));
    await click(row('cameras.json'));
    expect([...dialog().querySelectorAll('.ca-fileview-no')].map((n) => n.textContent)).toEqual(['1', '2', '3']);
    expect(foot()).toContain('JSON · 3 lines · 1.2 KB');
    // In its language's colors once those are in (syntax.ts).
    await vi.waitFor(async () => {
      await settle();
      expect(q('.ca-fileview-ln .ca-syn-constant')?.textContent).toBe('"eye"');
    });
    expect(q('.ca-fileview-code')?.classList.contains('is-wrap')).toBe(true);
    await click(q('.ca-fileview-wrap input'));
    expect(q('.ca-fileview-code')?.classList.contains('is-wrap')).toBe(false);
  });

  it('keeps its sidebar shut for a file only written about', async () => {
    await panel(null, <Markdown text="See `rooms.json`." />);
    await click(el.querySelector('.ca-ic-path'));
    expect(title()).toBe('rooms.json');
    expect(q('.ca-fileview-side')).toBeNull();
    expect(tool('Open in Zed')).not.toBeNull();
    await click(tool('Show the files'));
    expect(rows()).toHaveLength(5);
  });
});

describe('the preview’s Back and Forward', () => {
  // What waits to count as looked at does when a test says a moment went by (`linger`), and only
  // then, however slowly this machine runs it.
  const waiting = new Map<number, () => void>();
  beforeEach(() => {
    waiting.clear();
    const { setTimeout: set, clearTimeout: clear } = window;
    let id = 0;
    vi.spyOn(window, 'setTimeout').mockImplementation(((run: () => void, ms?: number) => {
      if (ms !== DWELL_MS) return set(run, ms);
      waiting.set(--id, run);
      return id;
    }) as unknown as typeof window.setTimeout);
    vi.spyOn(window, 'clearTimeout').mockImplementation(((was: number) => {
      if (!waiting.delete(was)) clear(was);
    }) as unknown as typeof window.clearTimeout);
  });
  afterEach(() => vi.restoreAllMocks());
  const linger = () => act(() => [...waiting.values()].forEach((run) => run()));
  const chord = async (keys: string, on: Element = document.activeElement!) => {
    const e = new KeyboardEvent('keydown', { ...keyOf(keys), bubbles: true, cancelable: true });
    act(() => void on.dispatchEvent(e));
    await settled();
    return e;
  };
  const goes = (label: string) => [tool(label)?.getAttribute('aria-disabled'), tool(label)?.title];
  const openList = async () => {
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
  };

  it('go through the files you opened, by the buttons and by ⌃- and ⌃⇧-', async () => {
    await openList();
    expect(goes('Back')).toEqual(['true', 'Back to the file you looked at before (⌃-)']);
    expect(goes('Forward')).toEqual(['true', 'Forward again, after going back (⌃⇧-)']);
    // A link in the document has the keyboard as it's opened, and goes with the document.
    const link = q('.ca-fileview-doc .ca-ic-path')!;
    act(() => link.focus());
    await click(link);
    expect([title(), goes('Back')]).toEqual(['rooms.json', ['false', 'Back to README.md (⌃-)']]);
    expect(document.activeElement).toBe(dialog());
    const behind = vi.fn();
    window.addEventListener('keydown', behind);
    const e = await chord('Ctrl+-');
    window.removeEventListener('keydown', behind);
    expect([title(), e.defaultPrevented, behind.mock.calls.length]).toEqual(['README.md', true, 0]);
    expect(row('README.md')?.getAttribute('aria-current')).toBe('true');
    expect([goes('Back')[0], goes('Forward')]).toEqual(['true', ['false', 'Forward to rooms.json (⌃⇧-)']]);
    // Nowhere further back.
    await chord('Ctrl+-');
    expect(title()).toBe('README.md');
    await chord('Ctrl+Shift+-');
    expect(title()).toBe('rooms.json');
    await click(tool('Back'));
    expect(title()).toBe('README.md');
    // Another one opened from here takes the place of what was ahead.
    await click(row('hero.png'));
    expect(goes('Forward')[0]).toBe('true');
    await click(tool('Back'));
    expect(title()).toBe('README.md');
  });

  it('pass over what the arrows only went by', async () => {
    await openList();
    await click(row('hero.png'));
    await press('ArrowRight');
    await press('ArrowRight');
    expect(title()).toBe('01-entry.png');
    await chord('Ctrl+-');
    expect(title()).toBe('hero.png');
    // Where the run came to is ahead, in the folder it's in.
    await click(q('.ca-fileview-twist'));
    expect(rows()).not.toContain('01-entry.png');
    await chord('Ctrl+Shift+-');
    expect([title(), row('01-entry.png')?.getAttribute('aria-current')]).toEqual(['01-entry.png', 'true']);
    // One gone on from by opening another is a stop, however it was come to.
    await press('ArrowRight');
    await click(row('README.md'));
    await chord('Ctrl+-');
    expect(title()).toBe('02-desks.png');
    await chord('Ctrl+-');
    expect(title()).toBe('01-entry.png');
  });

  it('stop at one the arrows brought up once you’ve looked at it a moment', async () => {
    await openList();
    await click(row('hero.png'));
    await press('ArrowRight');
    linger();
    await press('ArrowRight');
    expect(title()).toBe('01-entry.png');
    await chord('Ctrl+-');
    expect(title()).toBe('studio.png');
    await chord('Ctrl+-');
    expect(title()).toBe('hero.png');
  });

  it('don’t stop at one still on its way from its machine as you went by', async () => {
    let come: (v: unknown) => void = () => {};
    engine.answer('session_file_pull', (a: Record<string, unknown>) => {
      const name = nameOf(a.at as FileAt);
      return name === 'studio.png' ? new Promise((resolve) => (come = resolve)) : { got: 9, size: 9, path: `/fetched/${name}` };
    });
    await panel(MINI);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('hero.png'));
    await press('ArrowRight');
    expect([title(), !!q('.ca-fileview-get')]).toEqual(['studio.png', true]);
    linger();
    await press('ArrowRight');
    expect(title()).toBe('01-entry.png');
    await chord('Ctrl+-');
    expect(title()).toBe('hero.png');
    // Come, and looked at, it's a stop as any other.
    await press('ArrowRight');
    await act(async () => come({ got: 9, size: 9, path: '/fetched/studio.png' }));
    await settled();
    expect(q('.ca-fileview-pic')).not.toBeNull();
    linger();
    await press('ArrowRight');
    await chord('Ctrl+-');
    expect(title()).toBe('studio.png');
  });

  it('go on working once what had the keyboard is gone from the same file', async () => {
    await openList();
    await click(row('lobby.png'));
    const ask = q('.ca-fileview-acts button')!;
    act(() => ask.focus());
    await click(ask);
    expect([!!q('.ca-fileview-pic'), document.activeElement]).toEqual([true, dialog()]);
    await chord('Ctrl+-');
    expect(title()).toBe('README.md');
  });

  it('work from a folder’s filter, which is as you left it', async () => {
    await panel(null, <Markdown text="See `eye-level/`." />);
    await click(el.querySelector('.ca-ic-path'));
    const field = () => q('.ca-fileview-find input') as HTMLInputElement;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), 'cam');
      field().dispatchEvent(new Event('input', { bubbles: true }));
    });
    await settled();
    await press('Enter', field());
    expect(title()).toBe('cameras.json');
    await chord('Ctrl+-');
    expect([title(), field().value, document.activeElement]).toEqual(['eye-level/', 'cam', field()]);
    await chord('Ctrl+Shift+-', field());
    expect(title()).toBe('cameras.json');
  });

  it('come back to the line a file was opened at', async () => {
    engine.answer('file_text', (a: Record<string, unknown>) => ({ kind: 'text', text: /README/.test(a.path as string) ? 'See `rooms.json:2` and `rooms.json:3`.' : '{\n  "a": 1,\n  "b": 2\n}\n', clipped: false }));
    await openList();
    const at = () => q('.ca-fileview-ln.is-at')?.getAttribute('data-line');
    await click(q('.ca-fileview-doc .ca-ic-path'));
    expect(at()).toBe('2');
    await chord('Ctrl+-');
    await click(dialog().querySelectorAll('.ca-fileview-doc .ca-ic-path')[1]);
    expect(at()).toBe('3');
    await chord('Ctrl+-');
    await chord('Ctrl+Shift+-');
    expect([title(), at()]).toEqual(['rooms.json', '3']);
  });
});

describe('a folder’s filter', () => {
  const field = () => q('.ca-fileview-find input') as HTMLInputElement | null;
  const names = () => [...dialog().querySelectorAll('.ca-fileview-tile .ca-midcut, .ca-fileline-name')].map((n) => n.textContent);
  const at = () => q('.is-at .ca-midcut, .is-at .ca-fileline-name')?.textContent;
  const type = async (text: string) => {
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), text);
      field()!.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await settled();
  };

  it('narrows what’s in it to the names that hold what’s typed, and says how many of them', async () => {
    await panel(null, <Markdown text="See `eye-level/`." />);
    await click(el.querySelector('.ca-ic-path'));
    expect(names()).toEqual(['01-entry.png', '02-desks.png', 'cameras.json']);
    // With no list beside it for the arrows, the filter has the keyboard.
    expect(document.activeElement).toBe(field());
    // Return opens nothing before one's typed for, or moved to.
    await press('Enter', field()!);
    expect(title()).toBe('eye-level/');
    await type('DESK png');
    expect(names()).toEqual(['02-desks.png']);
    expect([...dialog().querySelectorAll('mark')].map((m) => m.textContent)).toEqual(['desk', 'png']);
    expect(foot()).toBe('1 of 3');
    await type('nowhere');
    expect(names()).toEqual([]);
    expect(q('.ca-fileview-unshown')?.textContent).toBe('Nothing in this folder has that in its name. Clear the filter');
    // Escape clears it before it closes the preview.
    await press('Escape', field()!);
    expect([field()?.value, names().length]).toEqual(['', 3]);
    await press('Escape', field()!);
    expect(document.querySelector('.ca-fileview')).toBeNull();
  });

  it('opens the one ↓ and ↑ are on with Return, and is as it was on the way back', async () => {
    await panel(null, <Markdown text="See `eye-level/`." />);
    await click(el.querySelector('.ca-ic-path'));
    await type('e');
    expect(at()).toBe('01-entry.png');
    await press('ArrowDown', field()!);
    await press('ArrowDown', field()!);
    await press('ArrowDown', field()!);
    expect(at()).toBe('cameras.json');
    await press('ArrowUp', field()!);
    expect(at()).toBe('02-desks.png');
    await press('Enter', field()!);
    expect(title()).toBe('02-desks.png');
    // The preview has the keyboard back, for its own arrows.
    expect(document.activeElement).toBe(dialog());
    await click(q('.ca-fileview-up'));
    expect([title(), field()?.value]).toEqual(['eye-level/', 'e']);
  });

  it('leaves the arrows to the list beside it until ⌘F', async () => {
    await panel(null);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('eye-level/'));
    expect(document.activeElement).not.toBe(field());
    act(() => dialog().dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: true, bubbles: true, cancelable: true })));
    expect(document.activeElement).toBe(field());
    await press('ArrowDown', field()!);
    expect([title(), at()]).toEqual(['eye-level/', '01-entry.png']);
  });

  /** `eye-level/` with folders of its own, and what the machine says is under it. */
  const light = file(`${DIR}/eye-level/light`, { kind: 'folder' });
  const under: FolderTree = {
    folders: [
      { way: '', files: INSIDE.map((f) => ({ name: f.name, size: f.size })) },
      { way: 'light', files: [{ name: 'dusk.png', size: 900 }, { name: 'cameras.txt', size: 40 }] },
      { way: 'node_modules', files: [], shut: true },
    ],
  };
  const withFolders = async (more: Partial<FolderList> = {}) => {
    engine.answer('file_folder', () => ({ ...folder(), entries: [...INSIDE, light], ...more }));
    await panel(null, <Markdown text="See `eye-level/`." />);
    await click(el.querySelector('.ca-ic-path'));
  };
  const notes = () => [...dialog().querySelectorAll('.ca-fileview-more')].map((n) => n.textContent);

  it('finds what’s in its folders too, asked of its machine once, with the way to each', async () => {
    engine.answer('file_folder_tree', () => under);
    await withFolders();
    expect(engine.sent('file_folder_tree')).toEqual([]);
    await type('cam');
    expect(names()).toEqual(['cameras.json', 'light/cameras.txt']);
    expect(q('.ca-fileview-further')?.textContent).toBe('In its folders');
    expect(foot()).toBe('1 of 4 · 1 in its folders');
    expect(notes()).toEqual(['Not looked in: node_modules/. Open one to filter what’s in it.']);
    await press('ArrowDown', field()!);
    expect(at()).toBe('light/cameras.txt');
    await press('Enter', field()!);
    expect([title(), ...[...dialog().querySelectorAll('.ca-fileview-up')].map((b) => b.textContent)]).toEqual(['cameras.txt', 'eye-level', 'light']);
    // Looked up as it opens: only its name was known.
    expect(engine.sent('file_look').flatMap((a) => (a as { files: FileAt[] }).files).some((f) => f.entry === 'light/cameras.txt')).toBe(true);
    await click(q('.ca-fileview-up'));
    expect(names()).toEqual(['cameras.json', 'light/cameras.txt']);
    await type('nowhere');
    expect(q('.ca-fileview-unshown')?.textContent).toBe('Nothing in this folder or the folders in it has that in its name. Clear the filter');
    expect(engine.sent('file_folder_tree')).toHaveLength(1);
  });

  it('turns through the pictures beside one it found, in a folder nothing had listed', async () => {
    const inLight = ['1.png', '2.png'].map((name) => file(`${DIR}/eye-level/light/${name}`));
    const asks = (at: FileAt) => at.entry === 'light';
    for (const held of [false, true]) {
      engine.answer('session_files', () => ({ bundles: [] }));
      engine.answer('file_folder_tree', () => ({ folders: [{ way: '', files: [] }, { way: 'light', files: inLight.map((f) => ({ name: f.name, size: f.size })) }] }));
      engine.answer('file_look', (a: Record<string, unknown>) => (a.files as FileAt[]).map((at) => (at.entry ? { ...inLight.find((f) => f.name === nameOf(at))!, protected: held } : VIEWS)));
      await withFolders();
      engine.answer('file_folder', (a: Record<string, unknown>) => (asks(a.at as FileAt) ? { folder: light, entries: inLight } : { ...folder(), entries: [...INSIDE, light] }));
      await type('light 1');
      const before = engine.sent('file_folder').length;
      await press('Enter', field()!);
      expect(title()).toBe('1.png');
      if (held) {
        // macOS asks about it: its folder isn't listed either until you say to show it.
        expect(engine.sent('file_folder')).toHaveLength(before);
        await click(q('.ca-fileview-acts button'));
      }
      expect(q('.ca-fileview-nth')?.textContent).toBe('1 / 2');
      expect(engine.sent('file_folder').slice(before).map((a) => (a as { asked: boolean }).asked)).toEqual([held]);
      await press('ArrowRight');
      expect([title(), q('.ca-fileview-nth')?.textContent]).toEqual(['2.png', '2 / 2']);
      await click(tool('Close'));
    }
  });

  it('shows what’s right in it meanwhile, and says what it couldn’t look through', async () => {
    let come: (tree: FolderTree) => void = () => {};
    engine.answer('file_folder_tree', () => new Promise<FolderTree>((resolve) => (come = resolve)));
    await withFolders({ more: true });
    expect(notes()).toEqual(['It holds more than this: these are the first 4.']);
    await type('dusk');
    expect([notes(), foot(), q('.ca-fileview-unshown')]).toEqual([['Looking in its folders…'], '0 of the first 4', null]);
    await act(async () => come({ folders: [{ way: '', files: [{ name: 'dusk-notes.md', size: 5 }] }, under.folders[1]], more: true }));
    await settled();
    // One past the most the folder lists is among its own.
    expect(names()).toEqual(['dusk-notes.md', 'light/dusk.png']);
    expect(foot()).toBe('1 here · 1 in its folders');
    expect(notes()).toEqual(['It holds too much to look through all of it.']);
  });

  it('says why another machine can’t look in its folders, and asks again next time', async () => {
    const why = 'Update Codealong on Kestrel mini to look inside a folder’s own folders from here.';
    engine.answer('session_folder_tree', () => {
      throw new Error(why);
    });
    engine.answer('session_folder', () => ({ ...folder(), entries: [...INSIDE, light] }));
    await panel(MINI);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('eye-level/'));
    await type('cam');
    expect([names(), notes()]).toEqual([['cameras.json'], [`Its folders weren’t looked in. ${why}`]]);
    engine.answer('session_folder_tree', () => under);
    await type('');
    await type('cam');
    expect(names()).toEqual(['cameras.json', 'light/cameras.txt']);
  });
});

describe('a file on another machine', () => {
  const said = (path: string) => ({ cursor: 120, n: 2, path });

  it('is asked for by where its session names it, and comes with its progress, which stops', async () => {
    const parts: ((v: unknown) => void)[] = [];
    engine.answer('session_file_pull', () => new Promise((resolve) => parts.push(resolve)));
    await panel(
      MINI,
      <NamesAt.Provider value={said}>
        <Markdown text="Sizes are in `rooms.json`, not `gone.json`." />
      </NamesAt.Provider>,
    );
    expect(engine.sent('session_file_stat')).toContainEqual({ key: KEY, files: [said('rooms.json'), said('gone.json')] });
    expect([...el.querySelectorAll('.ca-ic-path')].map((c) => c.textContent)).toEqual(['rooms.json']);
    await click(el.querySelector('.ca-ic-path'));
    expect(q('.ca-fileview-get')?.textContent).toContain('Getting it from Kestrel mini');
    expect(tool('Open locally')?.disabled).toBe(true);
    expect(tool('Copy path')?.disabled).toBe(false);
    await act(async () => parts.shift()!({ got: 1_000_000, size: 2_600_000 }));
    await settled();
    expect(q('.ca-fileview-got')?.textContent).toContain('1.0 of 2.6 MB');
    await click(q('.ca-fileview-got button'));
    expect(q('.ca-fileview-note')?.textContent).toContain('You stopped it');
    const asked = engine.sent('session_file_pull').length;
    await act(async () => parts.splice(0).forEach((p) => p({ got: 2_000_000, size: 2_600_000 })));
    await settled();
    expect(engine.sent('session_file_pull')).toHaveLength(asked);
    // Got again, it's shown from the copy here.
    engine.answer('session_file_pull', () => ({ got: 9, size: 9, path: '/fetched/rooms.json' }));
    await click(q('.ca-fileview-acts button'));
    expect(engine.sent('file_text')).toContainEqual({ path: '/fetched/rooms.json', asked: true });
    expect(tool('Open in Zed')).toBeNull();
    expect(tool('Reveal in Finder')).toBeNull();
    await click(tool('Open locally'));
    expect(engine.sent('open_file')).toContainEqual({ path: '/fetched/rooms.json' });
  });

  it('in a folder macOS protects is read only once you say so, there or here', async () => {
    await panel(MINI);
    await click(el.querySelector('.ca-fileschip'));
    await click(row('lobby.png'));
    const pulls = () => engine.sent('session_file_pull').filter((a) => (a as { at: FileAt }).at.path === LOBBY.path);
    expect(q('.ca-fileview-note')?.textContent).toContain('It’s in Documents on Kestrel mini. Showing it may bring up a question from macOS on that machine’s screen, not this one.');
    expect(pulls()).toEqual([]);
    await click(q('.ca-fileview-acts button'));
    expect(pulls().length).toBeGreaterThan(0);
    expect(pulls().every((a) => (a as { asked: boolean }).asked)).toBe(true);
    expect(q('.ca-fileview-pic')).not.toBeNull();
  });

  it('waits for its machine, and shows once it’s back', async () => {
    await panel(MINI);
    await panel({ ...MINI, online: false });
    await click(el.querySelector('.ca-fileschip'));
    expect(q('.ca-fileview-note')?.textContent).toContain('Kestrel mini is away');
    expect(tool('Save copy…')?.disabled).toBe(true);
    await panel(MINI);
    expect(q('.ca-fileview-doc')?.textContent).toContain('Sizes are in');
  });

  it('of a kind Codealong can’t show comes only to be opened or saved', async () => {
    const model = file(`${DIR}/sculpture.glb`, { size: 14_200_000 });
    engine.answer('session_files', () => ({ bundles: [{ cursor: 5, n: 0, at: 0, files: [model] }] }));
    engine.answer('save_copies', () => '~/Downloads');
    await panel(MINI, <FilesChip />, '@9f8e7d6c5b:claude:claude:northwind-3');
    await click(el.querySelector('.ca-fileschip'));
    expect(q('.ca-fileview-note')?.textContent).toContain('Codealong can’t show 3D models. Open a copy in an app on this machine.');
    expect(engine.sent('session_file_pull')).toEqual([]);
    await click([...dialog().querySelectorAll('.ca-fileview-acts button')][1]);
    expect(engine.sent('save_copies')).toEqual([{ files: ['/fetched/sculpture.glb'] }]);
  });

  it('opens an unapproved remote HTML page with asked false so its assets keep protection checks', async () => {
    const tour = file(`${DIR}/tour.html`, { size: 400 });
    engine.answer('session_files', () => ({ bundles: [{ cursor: 7, n: 0, at: 0, files: [tour] }] }));
    engine.answer('file_page', () => 'tok123');
    await panel(MINI, <FilesChip />, '@9f8e7d6c5b:claude:claude:northwind-4');
    await click(el.querySelector('.ca-fileschip'));
    expect(engine.sent('file_page')).toEqual([{ path: '/fetched/tour.html', asked: false, from: { key: '@9f8e7d6c5b:claude:claude:northwind-4', at: { cursor: 7, n: 0, path: tour.path } } }]);
    const url = q('iframe')!.getAttribute('src')!;
    expect(new URL('../renders/hero.webp', url).pathname).toBe('/tok123/renders/hero.webp');
    expect(new URL('hero.webp', url).pathname).not.toBe(new URL('../hero.webp', url).pathname);
  });

  it('never looks up full-path images in a remote Markdown preview on this Mac, even without an outer ImagesFrom provider', async () => {
    const doc = file(`${DIR}/notes.md`, { size: 200 });
    engine.answer('session_files', () => ({ bundles: [{ cursor: 11, n: 0, at: 0, files: [doc] }] }));
    engine.answer('file_text', () => ({ kind: 'text', text: `# Notes\n\n![Confirmed](${HERO.path})\n\n![Unconfirmed](/tmp/result.png)`, clipped: false }));
    act(() =>
      root.render(
        <SessionFilesHost sessionKey="@9f8e7d6c5b:claude:claude:northwind-5" device={MINI} folder={DIR} worktree={DIR} moved={1}>
          <FilesChip />
        </SessionFilesHost>,
      ),
    );
    await settled();
    await click(el.querySelector('.ca-fileschip'));
    expect(engine.sent('sent_files')).toEqual([]);
    expect(q('.ca-fileview-doc .ca-desc-img img')?.getAttribute('src')).toContain(encodeURIComponent('/fetched/hero.png'));
    expect(q('.ca-fileview-doc .ca-desc-noimg')?.textContent).toContain('Unconfirmed · on the session’s machine');
  });
});

describe('a teammate’s session', () => {
  const THEIRS = 'team:r1:laptop:s1';
  const said = (words: string) => (
    <PicturesFrom.Provider value={THEIRS}>
      <ItemAt.Provider value={{ cursor: 40, n: 0 }}>
        <NamesAt.Provider value={(path) => ({ cursor: 40, n: 0, path })}>
          <FilesChip />
          <Markdown text={words} />
        </NamesAt.Provider>
      </ItemAt.Provider>
    </PicturesFrom.Provider>
  );
  const show = async (children: React.ReactNode) => {
    act(() =>
      root.render(
        <ImagesFrom.Provider value={pictureFrom(THEIRS)}>
          <SessionFilesHost sessionKey={THEIRS} device={null} teammate={{ name: 'Sam', offline: false }} folder="" worktree="" moved={1}>
            {children}
          </SessionFilesHost>
        </ImagesFrom.Provider>,
      ),
    );
    await settled();
  };

  it('has no files until their computer says it shares them, and never looks for theirs on this Mac', async () => {
    engine.answer('session_files', () => Promise.reject(new Error('Its files aren’t shared with the team.')));
    await show(<FilesReach />);
    expect(el.textContent).toBe('none');
    expect([...engine.sent('session_file_stat'), ...engine.sent('path_kinds'), ...engine.sent('file_look')]).toEqual([]);
  });

  it('opens what was handed over by its name, from their computer', async () => {
    const hero = file('hero.png');
    engine.answer('session_files', () => ({ bundles: [{ cursor: 40, n: 1, at: 1, caption: 'The new page', files: [hero] }] }));
    await show(<FilesChip />);
    await click(el.querySelector('.ca-fileschip'));
    expect(engine.sent('session_file_pull')).toContainEqual({ key: THEIRS, at: { cursor: 40, n: 1, path: 'hero.png' }, asked: false });
    expect(dialog().querySelector('.ca-devbadge')?.textContent).toBe('Sam');
  });

  it('asks for the pictures its conversation shows by where they are in it, and for no other file it names', async () => {
    engine.answer('session_files', () => ({ bundles: [] }));
    engine.answer('session_picture', (a: Record<string, unknown>) => (a.path === '/tmp/after.png' ? '0123456789abcdef.png' : 'fedcba9876543210.png'));
    await show(said('![After](/tmp/after.png) ![Pasted image](images/fedcba9876543210.png) The key is in `/Users/sam/projects/shop/.env`, see `src/pay.rs`.'));
    expect(engine.sent('session_picture')).toEqual([
      { key: THEIRS, cursor: 40, n: 0, path: '/tmp/after.png' },
      { key: THEIRS, cursor: 40, n: 0, path: 'images/fedcba9876543210.png' },
    ]);
    expect(el.querySelectorAll('.ca-md-img img')).toHaveLength(2);
    const looked = engine.sent('session_file_stat').flatMap((a) => (a as { files: FileAt[] }).files.map((f) => f.path));
    expect(looked.sort()).toEqual(['/tmp/after.png', 'images/fedcba9876543210.png']);
    expect([...engine.sent('path_kinds'), ...engine.sent('file_look')]).toEqual([]);
  });
});

/** Whether the conversation around has files to ask for. */
function FilesReach() {
  return <>{useFilesFrom() ? 'some' : 'none'}</>;
}

describe('a card of what a call presented', () => {
  const sent = { files: BUNDLES[0].files.map((f) => f.path), caption: BUNDLES[0].caption };

  it('is the same here and on another machine: pictures, folders to look in, and Open all', async () => {
    for (const device of [null, MINI]) {
      await panel(device, <SentFiles sent={sent} cursor={40} n={1} at={0} />);
      expect(el.querySelector('.ca-present-caption')?.textContent).toBe(BUNDLES[0].caption);
      expect([...el.querySelectorAll('.ca-present-shot .ca-midcut')].map((n) => n.textContent)).toEqual(['hero.png', 'studio.png']);
      const srcs = [...el.querySelectorAll('.ca-present-shot img')].map((i) => i.getAttribute('src'));
      expect(srcs).toHaveLength(2);
      expect(srcs[0]).toContain(encodeURIComponent(device ? '/fetched/hero.png' : HERO.path));
      const card = el.querySelector('.ca-foldercard')!;
      expect(card.querySelector('.ca-foldercard-what')?.textContent).toBe('2 images, 1 file');
      expect(card.querySelectorAll('.ca-foldercard-peek img')).toHaveLength(2);
      await click(card);
      expect(title()).toBe('eye-level/');
      expect(q('.ca-fileview-side')).not.toBeNull();
      await click(tool('Close'));
      await click(el.querySelector('.ca-present-head button'));
      expect(title()).toBe('hero.png');
      await click(tool('Close'));
    }
  });

  it('asks nothing of a protected picture, and names what’s gone', async () => {
    await panel(MINI, <SentFiles sent={{ files: [LOBBY.path, '/tmp/gone.png'] }} cursor={90} n={0} at={0} />);
    expect(engine.sent('session_file_pull').filter((a) => (a as { at: FileAt }).at.path === LOBBY.path)).toEqual([]);
    expect(el.querySelectorAll('.ca-present-shot img')).toHaveLength(0);
    expect([...el.querySelectorAll('.ca-midcut')].map((n) => n.textContent)).toEqual(['lobby.png', 'gone.png']);
  });
});
