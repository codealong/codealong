// Opens PREVIEW_FILES' session for a screenshot (PREVIEW_INIT, with PREVIEW_DEVICES' sample): the
// one devices-sample.json has on the Mac mini, or with `here` one on this machine.
// `window.__FILES_SHOW__`, set by an init that goes on to this one, says what of it, in words:
// thread (the default), image, coming, markdown, pdf, code, folder, filter (with folder: words typed in its
// filter), page, binary or protected; and find, with markdown, code or pdf: words found in it.
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  const words = (window.__FILES_SHOW__ || 'thread').split(' ');
  const has = (word) => words.includes(word);
  // A screenshot's page draws no frames for it to say what's in view by: every picture is.
  delete window.IntersectionObserver;
  const board = await (await fetch('./board.json')).json();
  const own = board.lanes.filter((l) => !l.hidden && l.sessions.length > 0)[has('here') ? 0 : 1].sessions[0].key;
  const key = has('here') ? own : '@9f8e7d6c5b:' + own;
  if (has('coming')) window.__PULLS__ = (a) => (/08-plan/.test(a.at.path) ? new Promise((r) => setTimeout(() => r({ got: 1100000, size: 2600000 }), 50)) : null);
  const row = await until(() => q('[id$="::' + key + '"]'), 20000, 'the session');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  await until(() => all('.ca-present').length === 3 && q('.ca-fileschip'), 15000, 'what it presented');
  const pick = async (label) => (await until(() => all('.ca-fileview-pick').find((r) => r.textContent.startsWith(label)), 10000, label)).click();
  if (has('thread')) {
    await wait(1200);
    const thread = q('.ca-present').closest('.ca-thread');
    thread.scrollTop = q('.ca-present').offsetTop - thread.offsetTop - 130;
    return;
  }
  q('.ca-fileschip').click();
  await until(() => q('.ca-fileview'), 10000, 'the preview');
  if (has('image')) await pick('07-drawing');
  if (has('coming')) await pick('08-plan');
  if (has('markdown')) await pick('README');
  if (has('pdf')) {
    await pick('brief.pdf');
    await until(() => all('.ca-pdf-canvas').some((c) => c.width > 0) && q('.ca-pdf-text span'), 15000, 'the PDF pages');
  }
  if (has('code')) await pick('rooms.json');
  if (has('page')) await pick('tour.html');
  if (has('folder')) await pick('eye-level/');
  if (has('filter')) {
    const field = await until(() => q('.ca-fileview-find input'), 10000, 'the folder’s filter');
    field.focus();
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, 'room');
    field.dispatchEvent(new Event('input', { bubbles: true }));
  }
  if (has('protected')) await pick('lobby');
  if (has('binary')) {
    await pick('kestrel-mark/');
    await pick('sculpture');
  }
  if (has('find')) {
    (await until(() => q('.ca-fileview-foot [aria-label="Find in the file"]'), 10000, 'the file’s find')).click();
    const field = await until(() => q('.ca-fileview .ca-findbar input'), 3000, 'its bar');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, has('pdf') ? 'studio' : has('code') ? 'room' : 'render');
    field.dispatchEvent(new Event('input', { bubbles: true }));
  }
  if (['code', 'page', 'binary', 'coming', 'protected'].some(has)) q('.ca-fileview-toggle').click();
})().catch((e) => { document.title = 'init: ' + e.message; });
