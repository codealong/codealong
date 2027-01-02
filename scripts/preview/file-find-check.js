// Checks ⌘F in the file preview (ui/filePreview/, by ui/WindowFind.tsx kept to the file), over
// PREVIEW_FILES' sample of a session here: the bar sits over the file with the keyboard in it, from
// the key or the foot's button; each match is marked where its words are, in a document, its source,
// code and a PDF, and the one you're on is brought into view; the window behind isn't marked; and
// Escape closes the bar before the preview.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/file-find-check.js
// @fixture-run: PREVIEW_PLATFORM=linux PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/file-find-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  const linux = window.__CODEALONG_PLATFORM__ === 'linux';
  const session = (await (await fetch('./board.json')).json()).lanes.filter((l) => !l.hidden && l.sessions.length > 0)[0].sessions[0].key;
  const text = (sel) => (q(sel) ? q(sel).textContent : '');
  const field = () => q('.ca-fileview .ca-findbar input');
  const count = () => text('.ca-findbar-count');
  const press = (init) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init)));
  const find = () => press({ key: 'f', code: 'KeyF', metaKey: !linux, ctrlKey: linux });
  const type = (words) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field(), words);
    field().dispatchEvent(new Event('input', { bubbles: true }));
  };
  const counted = (says, what) => until(() => count() === says, 8000, what + ': ' + says).catch((e) => { throw new Error(e.message + ', not ' + count()); });
  const pick = async (name) => {
    (await until(() => all('.ca-fileview-pick').find((r) => r.textContent.startsWith(name)), 8000, name + ' in the list')).click();
    await until(() => text('.ca-fileview-title') === name, 8000, name);
  };
  const at = () => Array.from(CSS.highlights.get('ca-find-in') || [])[0];
  const inStage = (r) => { const s = q('.ca-fileview-stage').getBoundingClientRect(); return r.top >= s.top && r.bottom <= s.bottom && r.left >= s.left && r.right <= s.right; };
  // Every box over the words it marks: what's under its middle says them (the bar aside).
  const over = (sel, words) => all('.ca-findmarks.is-within > span').map((b) => {
    const r = b.getBoundingClientRect();
    return document.elementsFromPoint(r.left + r.width / 2, r.top + r.height / 2).some((el) => el.matches(sel + ', ' + sel + ' *') && el.textContent.toLowerCase().includes(words));
  });
  const marked = async (what, sel, words) => {
    // Drawn again a frame after what they're on moves.
    await until(() => over(sel, words).length > 0 && over(sel, words).every(Boolean), 3000, what + '’s marks').catch(() => {});
    check(what + ': each match in sight is marked where it is, and the one you’re on is in view', over(sel, words).length > 0 && over(sel, words).every(Boolean) && inStage(at().getBoundingClientRect()), over(sel, words).join(', ') + ' | ' + JSON.stringify(at().getBoundingClientRect()));
  };

  const row = await until(() => q('[id$="::' + session + '"]'), 20000, 'the session');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => q('.ca-fileschip'), 15000, 'the header’s files')).click();

  await pick('README.md');
  await until(() => q('.ca-fileview-doc .ca-md-img img') && q('.ca-fileview-doc .ca-md-img img').naturalWidth > 0, 10000, 'the document and its picture');
  q('.ca-fileview').focus();
  find();
  await until(field, 3000, 'the bar');
  check('⌘F opens one bar, with the keyboard in it', document.activeElement === field() && all('.ca-findbar').length === 1);
  const [bar, stage] = [q('.ca-findbar').getBoundingClientRect(), q('.ca-fileview-stage').getBoundingClientRect()];
  check('the bar is over the file, clear of its edge', bar.top >= stage.top && bar.right < stage.right && bar.left > stage.left, JSON.stringify(bar));
  type('render');
  await until(() => /^1 of \d+$/.test(count()), 5000, 'the first match');
  await marked('a document', '.ca-fileview-doc', 'render');
  check('nothing behind the preview is marked', !CSS.highlights.get('ca-find-at') && all('.ca-findmarks').length === 1);
  press({ key: 'Enter', shiftKey: true });
  await until(() => /^(\d+) of \1$/.test(count()), 3000, '⇧⏎ round to the last');
  await until(() => inStage(at().getBoundingClientRect()), 3000, 'the last match, scrolled to');
  await until(() => over('.ca-fileview-doc', 'render').every(Boolean), 3000, 'the marks, moved as it scrolled');
  check('the last match is clear of the bar', at().getBoundingClientRect().top >= q('.ca-findbar').getBoundingClientRect().bottom || at().getBoundingClientRect().right <= q('.ca-findbar').getBoundingClientRect().left);

  all('.ca-fileview-foot [role="radio"]')[1].click();
  await until(() => at() && at().startContainer.parentElement.closest('.ca-fileview-ln'), 5000, 'its source, found in');
  await marked('its source', '.ca-fileview-ln', 'render');
  press({ key: 'Escape' });
  await until(() => !q('.ca-findbar'), 3000, 'the bar closed');
  check('Escape closes the bar, its marks with it, and not the preview', !!q('.ca-fileview') && !at() && !q('.ca-findmarks') && q('.ca-fileview').contains(document.activeElement));

  await pick('rooms.json');
  await until(() => q('.ca-fileview-code .ca-syn-constant'), 10000, 'the code, in its colors');
  q('.ca-fileview-foot [aria-label="Find in the file"]').click();
  await until(field, 3000, 'the bar, from the foot');
  type('"id": "');
  await until(() => /^1 of \d+$/.test(count()), 5000, 'words over several colors');
  await marked('code', '.ca-fileview-ln', '"id": "');

  await pick('brief.pdf');
  await until(() => all('.ca-pdf-canvas').every((c) => c.width > 0) && all('.ca-pdf-text span').length > 20, 15000, 'the PDF');
  q('.ca-fileview').focus();
  find();
  await until(field, 3000, 'the bar over the PDF');
  type('kestrel');
  await counted('1 of 3', 'on both its pages');
  press({ key: 'Enter', shiftKey: true });
  await counted('3 of 3', '⇧⏎ to the last page’s');
  await until(() => inStage(at().getBoundingClientRect()), 3000, 'the last page’s, scrolled to');
  await until(() => over('.ca-pdf-text', 'kestrel').every(Boolean), 3000, 'the PDF’s marks');
  // Zoomed, the marks are where the words went, and the match you're on is the same one.
  type('studio');
  await counted('3 of 3', 'the nearest, back up the PDF');
  press({ key: 'Enter' });
  await counted('1 of 3', '⏎ round to the first');
  const word = at().startContainer;
  const drawn = () => all('.ca-pdf-canvas')[0].width;
  const was = drawn();
  q('.ca-fileview-zoom [aria-label="Zoom in"]').click();
  await until(() => drawn() > was, 8000, 'the PDF drawn bigger');
  check('a zoom keeps the match you’re on', at() && at().startContainer === word && count() === '1 of 3', count());
  await marked('the PDF, zoomed', '.ca-pdf-text', 'studio');
  type('wool rug, and the drawing');
  await counted('1 of 1', 'words from one line into the next');

  await pick('07-drawing-studio.jpg');
  await until(() => q('.ca-fileview-pic'), 8000, 'a picture');
  find();
  await wait(200);
  check('a picture has nothing to find in', !q('.ca-findbar') && !q('.ca-fileview-foot [aria-label="Find in the file"]'));
  done();
})().catch(stopped);
