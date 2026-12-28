// Checks the files a session presents and names (SentFiles.tsx, ui/filePreview/), of a session on
// another machine and of one here, over PREVIEW_FILES' sample: the header's count of what it
// presented; its cards, with pictures, folders to look in and a line for each other file; the paths
// it writes, which open where they're there; and the preview: its list, the arrows, a folder no one
// gets above, Back and Forward, each kind of file in its view, one macOS protects read only once
// it's asked for, one coming from its machine with a way to stop it, and what can be done from each
// machine.
// @fixture-run: PREVIEW_WAIT=90000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-files-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_WAIT=90000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-files-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  // devices-sample.json shows the board's second worktree with sessions as the Mac mini's.
  const lanes = (await (await fetch('./board.json')).json()).lanes.filter((l) => !l.hidden && l.sessions.length > 0);
  const text = (sel, root) => (q(sel, root) ? q(sel, root).textContent : '');
  const title = () => text('.ca-fileview-title');
  const rows = () => all('.ca-fileview-row').map((r) => text('.ca-midcut', r));
  const pick = async (name) => {
    const row = await until(() => all('.ca-fileview-pick').find((r) => text('.ca-midcut', r) === name), 8000, name + ' in the list');
    row.click();
    await until(() => title() === name, 8000, name + ' shown');
  };
  const key = (k) => q('.ca-fileview').dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
  const chord = (ahead) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: ahead ? '_' : '-', code: 'Minus', ctrlKey: true, shiftKey: ahead, bubbles: true, cancelable: true }));
  const way = (label) => q('.ca-fileview-travel [aria-label="' + label + '"]');
  const tool = (label) => q('.ca-fileview-tools [aria-label="' + label + '"]');
  const loaded = (img) => img && img.complete && img.naturalWidth > 0;
  let from = 0;
  const asked = (cmd, name) => window.__calls.slice(from).filter((c) => c[0] === cmd && JSON.stringify(c[1]).includes(name));

  for (const away of [true, false]) {
    from = window.__calls.length;
    const where = away ? 'On the Mac mini: ' : 'Here: ';
    const session = away ? '@9f8e7d6c5b:' + lanes[1].sessions[0].key : lanes[0].sessions[0].key;
    const row = await until(() => q('[id$="::' + session + '"]'), 20000, 'the session');
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    await until(() => q('[data-shows-session="' + session + '"] .ca-fileschip'), 15000, where + 'the header’s files');
    const panel = q('[data-shows-session="' + session + '"]');
    await until(() => all('.ca-present', panel).length === 3, 10000, where + 'the cards');

    // The header counts what it named, not the nine files in its folders.
    check(where + 'the header counts what it presented', text('.ca-fileschip', panel) === '9 files, 2 folders', text('.ca-fileschip', panel));
    const [views, built, lobby] = all('.ca-present', panel);
    // Pictures from another machine are asked for once they're near what's in view.
    check(where + 'its pictures wait until they’re near', !away || asked('session_file_pull', '06-living').length === 0);
    views.scrollIntoView();
    await until(() => all('.ca-present-shot img', views).length === 3 && all('.ca-present-shot img', views).every(loaded), 10000, where + 'its pictures');
    check(where + 'a card has what was said of the files', /The three finished views/.test(text('.ca-present-caption', views)));
    const cards = all('.ca-foldercard', views);
    check(where + 'a folder of pictures shows a few and says what it holds', cards.length === 2 && text('.ca-foldercard-what', cards[0]) === '6 images, 1 file' && all('.ca-foldercard-peek .ca-filethumb', cards[0]).length === 3, cards.map((c) => c.textContent).join(' | '));
    check(where + 'a folder without any names its files', /sculpture\.glb, manifest\.json/.test(cards[1].textContent) && /4 files/.test(cards[1].textContent), cards[1].textContent);
    check(where + 'each other file is a line', all('.ca-fileline', built).map((l) => l.textContent).join(' | ') === 'tour.htmlHTML · 214 KB | README.mdMarkdown · 2.1 KB | brief.pdfPDF · 3.5 KB | rooms.jsonJSON · 1.8 KB', all('.ca-fileline', built).map((l) => l.textContent).join(' | '));
    check(where + 'nothing in the cards is wider than they are', all('.ca-present', panel).every((c) => c.scrollWidth <= c.clientWidth + 1));
    check(where + 'a protected picture isn’t read for its card', !q('img', lobby) && asked('session_file_pull', 'lobby-before').length === 0);

    // The paths in its reply open where they're there.
    const paths = await until(() => { const p = all('.ca-thread-agent .ca-ic-path', panel).map((c) => c.textContent); return p.length >= 8 && p; }, 10000, where + 'the paths in its reply');
    check(where + 'the paths it writes open, but for one that went', paths.includes('drafts/rooms.json') && paths.includes('renders/eye-level/') && paths.includes('/tmp/kestrel-preview/tour.html') && !paths.includes('drafts/gone.json'), paths.join(', '));
    all('.ca-thread-agent .ca-ic-path', panel).find((c) => c.textContent === 'drafts/rooms.json').click();
    await until(() => title() === 'rooms.json' && q('.ca-fileview-code'), 10000, where + 'the file it wrote about');
    check(where + 'a file it only wrote about opens with the list shut', !q('.ca-fileview-side') && !!q('.ca-fileview-toggle'));
    await until(() => q('.ca-fileview-code .ca-syn-constant'), 10000, where + 'its colors');
    check(where + 'code has its lines numbered, out of what’s selected', getComputedStyle(q('.ca-fileview-no')).userSelect === 'none' && all('.ca-fileview-ln').length > 30);
    check(where + 'the foot says what it is', /^JSON · \d+ lines · 1\.8 KB/.test(text('.ca-fileview-foot')), text('.ca-fileview-foot'));
    const can = all('.ca-fileview-tools button').map((b) => b.getAttribute('aria-label')).join(', ');
    check(where + 'it offers what its machine allows', can === (away ? 'Open locally, Save copy…, Copy path, Close' : 'Open in Cursor, Open, Reveal in Finder, Copy path, Close'), can);
    check(where + 'its machine is named only when it’s another', !!q('.ca-fileview .ca-devbadge') === away);
    key('Escape');
    await until(() => !q('.ca-fileview'), 5000, 'closed');

    // The list, and the ways through it.
    q('.ca-fileschip', panel).click();
    await until(() => q('.ca-fileview-side'), 10000, where + 'the list');
    check(where + 'the list has what it presented, together as it did', all('.ca-fileview-group').length === 3 && rows().length === 11, rows().join(', '));
    await pick('07-drawing-studio.jpg');
    await until(() => loaded(q('.ca-fileview-pic')), 10000, where + 'the picture');
    await until(() => text('.ca-fileview-nth') === '2 / 10', 10000, where + 'its folders’ pictures counted, ' + text('.ca-fileview-nth'));
    const pic = q('.ca-fileview-pic').getBoundingClientRect();
    const stage = q('.ca-fileview-stage').getBoundingClientRect();
    check(where + 'a picture fits its place', pic.width <= stage.width && pic.height <= stage.height && pic.height > 100, `${pic.width}x${pic.height} in ${stage.width}x${stage.height}`);
    key('ArrowRight');
    await until(() => /^08-plan/.test(title()), 8000, where + '→ to the next');
    key('ArrowRight');
    await until(() => title() === '01-entry.jpg', 8000, where + '→ into the folder');
    check(where + '→ goes on into the folder, which opens in the list', rows().includes('cameras.json') && text('.ca-fileview-up') === 'eye-level');
    key('ArrowUp');
    await until(() => title() === 'cameras.json', 8000, where + '↑ up the list');
    all('.ca-fileview-up')[0].click();
    await until(() => title() === 'eye-level/' && all('.ca-fileview-tile img').length === 6, 10000, where + 'the folder');
    check(where + 'a folder’s pictures are a grid, its other files lines under them', all('.ca-fileview-folder .ca-fileline').length === 1 && /^6 images, 1 file · 9\.3 MB/.test(text('.ca-fileview-foot')), text('.ca-fileview-foot'));
    check(where + 'there’s no way up from it', !q('.ca-fileview-up'));
    q('.ca-fileview-foot [aria-label="List"]').click();
    await until(() => all('.ca-fileview-folder .ca-fileline').length === 7, 5000, where + 'the folder as a list');

    // Its filter, over what scrolls: ⌘F, some words, and Return on the one it leaves.
    q('.ca-fileview').dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: true, bubbles: true, cancelable: true }));
    const field = q('.ca-fileview-find input');
    check(where + '⌘F brings the keyboard to the folder’s filter', !!field && document.activeElement === field);
    const over = q('.ca-fileview-find').getBoundingClientRect();
    check(where + 'the filter keeps to the preview, over what’s in the folder', over.bottom <= q('.ca-fileview-stage').getBoundingClientRect().top + 1 && field.getBoundingClientRect().width > 100);
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, 'cam json');
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await until(() => all('.ca-fileview-folder .ca-fileline').length === 1, 5000, where + 'what the filter leaves');
    check(where + 'the filter says how many it leaves, its words marked', text('.ca-fileview-foot') === '1 of 7' && all('.ca-fileview-folder mark').map((m) => m.textContent).join() === 'cam,json', text('.ca-fileview-foot'));
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await until(() => title() === 'cameras.json', 8000, where + 'the one Return opens');

    await pick('README.md');
    const doc = await until(() => q('.ca-fileview-doc'), 10000, where + 'the document');
    await until(() => loaded(q('.ca-md-img img', doc)), 10000, where + 'the document’s own picture');
    const links = await until(() => { const l = all('.ca-ic-path', doc); return l.length >= 4 && l; }, 10000, where + 'the paths the document names');
    links.find((c) => c.textContent === 'drafts/rooms.json').click();
    await until(() => title() === 'rooms.json', 8000, where + 'a path in the document, opened in place');
    // Back to the document and on to the file again, by the keys and the buttons beside the list's.
    check(where + 'the preview has the keyboard after a link in it opened', document.activeElement === q('.ca-fileview'));
    chord(false);
    await until(() => title() === 'README.md' && q('.ca-fileview-doc'), 8000, where + '⌃- back to the document');
    check(where + 'Forward says where it goes, by its name', way('Forward').getAttribute('aria-disabled') === 'false' && /^Forward to rooms\.json \(/.test(way('Forward').title), way('Forward').title);
    chord(true);
    await until(() => title() === 'rooms.json', 8000, where + '⌃⇧- forward again');
    check(where + 'and there’s nothing ahead of it', way('Forward').getAttribute('aria-disabled') === 'true');
    way('Back').click();
    await until(() => title() === 'README.md', 8000, where + 'Back, by its button');
    const beside = [q('.ca-fileview-toggle'), way('Back'), way('Forward'), q('.ca-fileview-id')].map((el) => el.getBoundingClientRect());
    check(where + 'Back and Forward sit between the list’s button and the name', beside.every((r, i) => r.width > 0 && (i === 0 || r.left >= beside[i - 1].right - 1)), beside.map((r) => Math.round(r.left) + '–' + Math.round(r.right)).join(', '));

    await pick('tour.html');
    const frame = await until(() => q('.ca-fileview-html'), 10000, where + 'the page');
    check(where + 'a page runs in a sandbox of its own', frame.getAttribute('sandbox') === 'allow-scripts' && /Sandboxed/.test(text('.ca-fileview-foot')));
    all('.ca-fileview-foot [role="radio"]')[1].click();
    await until(() => /<!doctype html>/.test(text('.ca-fileview-code')), 5000, where + 'the page’s source');

    await pick('brief.pdf');
    await until(() => all('.ca-pdf-page').length === 2 && q('.ca-pdf-canvas').width > 0 && /Interior Lighting/.test(text('.ca-pdf-text')) && all('.ca-pdf-link').length === 2, 15000, where + 'the PDF');
    check(where + 'a PDF shows its page count, text, and safe links', /^2 pages · PDF · 3\.5 KB/.test(text('.ca-fileview-facts')) && text('.ca-fileview-nth') === '1 / 2' && all('.ca-pdf-link').length === 2, text('.ca-fileview-foot') + ' | links=' + all('.ca-pdf-link').length);
    q('.ca-fileview-nth [aria-label="Next page"]').click();
    await until(() => text('.ca-fileview-nth') === '2 / 2', 5000, where + 'next PDF page');
    const pdfPct = q('.ca-fileview-zoompct');
    pdfPct.click();
    await until(() => text('.ca-fileview-zoompct') === '100%', 5000, where + 'PDF 100% zoom');
    q('.ca-fileview-zoom [aria-label="Zoom in"]').click();
    await until(() => text('.ca-fileview-zoompct') === '125%', 5000, where + 'PDF zoomed in');

    await pick('lobby-before.heic');
    await until(() => q('.ca-fileview-note'), 5000, where + 'why it waits');
    const why = text('.ca-fileview-note');
    check(where + 'one macOS protects says where its question comes up', away ? /It’s in Documents on Mac mini\. Showing it may bring up a question from macOS on that machine’s screen, not this one\./.test(why) : /It’s in Documents\. Showing it may bring up a question from macOS/.test(why), why);
    check(where + 'and isn’t read until you say so', asked('session_file_pull', 'lobby-before').length === 0 && tool('Copy image').disabled);
    q('.ca-fileview-acts button').click();
    await until(() => !q('.ca-fileview-note'), 8000, where + 'the protected file, asked for');
    check(where + 'then it’s asked for as you did', !away || asked('session_file_pull', 'lobby-before').every((c) => c[1].asked));

    await pick('kestrel-mark/');
    await until(() => rows().includes('sculpture.glb'), 8000, where + 'the folder without pictures');
    // The filter finds what's in its folders too, by a name or the way to it.
    all('.ca-fileview-pick').find((r) => text('.ca-midcut', r) === 'kestrel-mark/').click();
    await until(() => title() === 'kestrel-mark/' && q('.ca-fileview-find input'), 8000, where + 'the folder with one in it');
    const deep = q('.ca-fileview-find input');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(deep, 'sculpt');
    deep.dispatchEvent(new Event('input', { bubbles: true }));
    const further = await until(() => q('.ca-fileview-further + .ca-filelines .ca-fileline'), 8000, where + 'what’s further in');
    check(where + 'the filter finds what’s in its folders, with the way to each', text('.ca-fileline-name', further) === 'source/sculpture.blend' && text('.ca-fileview-foot') === '1 of 3 · 1 in its folders', further.textContent + ' | ' + text('.ca-fileview-foot'));
    check(where + 'its name shows whole beside the way to it', q('.ca-fileline-own', further).scrollWidth <= q('.ca-fileline-own', further).clientWidth);
    further.click();
    await until(() => title() === 'sculpture.blend', 8000, where + 'one further in, opened');
    check(where + 'the way back goes through the folders it’s in', all('.ca-fileview-up').map((b) => b.textContent).join('/') === 'kestrel-mark/source');
    await pick('sculpture.glb');
    await until(() => /can’t show 3D models/.test(text('.ca-fileview-note')), 5000, where + 'what it can’t show');
    check(where + 'one it can’t show isn’t brought until it’s opened', asked('session_file_pull', 'sculpture').length === 0);

    if (away) {
      // On its way, with a way to stop it, which stops at once.
      window.__PULLS__ = (a) => (/walkthrough/.test(a.at.path) ? new Promise((r) => setTimeout(() => r({ got: 1100000, size: 8600000 }), 100)) : null);
      await pick('walkthrough.mp4');
      await until(() => /1\.1 of 8\.6 MB/.test(text('.ca-fileview-got')), 8000, 'how far along it is');
      check('it says where it’s coming from', /Getting it from Mac mini/.test(text('.ca-fileview-get')));
      q('.ca-fileview-got button').click();
      await until(() => /You stopped it/.test(text('.ca-fileview-note')), 3000, 'stopped');
      const so = asked('session_file_pull', 'walkthrough').length;
      await wait(400);
      check('stopped, it asks for no more', asked('session_file_pull', 'walkthrough').length === so);
      window.__PULLS__ = null;
    }
    const box = q('.ca-fileview').getBoundingClientRect();
    check(where + 'the preview keeps to the window', box.left >= 0 && box.top >= 0 && box.right <= innerWidth && box.bottom <= innerHeight);
    key('Escape');
    await until(() => !q('.ca-fileview'), 5000, 'closed');
  }
  done();
})().catch(stopped);
