// Checks zooming a PDF in the file preview (ui/filePreview/usePdfZoom.ts), over PREVIEW_FILES'
// sample: ⌘-scroll grows its pages with what's under the pointer staying there, on the second page
// too, a plain scroll only moves them, their words and links keep to what's drawn, and the pages are
// drawn again, never blank meanwhile, once the wheel stops.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/pdf-zoom-check.js
// @fixture-run: PREVIEW_PLATFORM=linux PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/pdf-zoom-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  const linux = window.__CODEALONG_PLATFORM__ === 'linux';
  const lanes = (await (await fetch('./board.json')).json()).lanes.filter((l) => !l.hidden && l.sessions.length > 0);
  const session = lanes[0].sessions[0].key;
  const row = await until(() => q('[id$="::' + session + '"]'), 20000, 'the session');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => q('[data-shows-session="' + session + '"] .ca-fileschip'), 15000, 'the header’s files')).click();
  (await until(() => all('.ca-fileview-pick').find((r) => /^brief\.pdf/.test(r.textContent)), 10000, 'the PDF in the list')).click();
  // Whether a page has anything drawn on it: some of it isn't the paper.
  const inked = (page) => {
    const c = q('.ca-pdf-canvas', page);
    if (!c.width) return false;
    const d = c.getContext('2d').getImageData(0, 0, c.width, Math.min(c.height, 600)).data;
    for (let i = 0; i < d.length; i += 4) if (d[i + 3] === 255 && d[i] < 160) return true;
    return false;
  };
  // A page's words can be laid out before it's drawn.
  await until(() => all('.ca-pdf-page').length === 2 && all('.ca-pdf-page').every(inked) && all('.ca-pdf-text').every((t) => t.querySelector('span')) && all('.ca-pdf-link').length === 2, 20000, 'the pages');
  const stage = q('.ca-fileview-stage.is-pdf');
  const [first, second] = all('.ca-pdf-page');
  const rect = (el) => el.getBoundingClientRect();
  const percent = () => q('.ca-fileview-zoompct').textContent;
  const at = { x: rect(stage).left + rect(stage).width * 0.65, y: rect(stage).top + rect(stage).height * 0.3 };
  const wheel = (deltaY, zooms) => {
    const e = new WheelEvent('wheel', { deltaY, metaKey: zooms && !linux, ctrlKey: zooms && linux, clientX: at.x, clientY: at.y, bubbles: true, cancelable: true });
    stage.dispatchEvent(e);
    return e.defaultPrevented;
  };
  // Ctrl and the wheel is a pinch too, four times as quick.
  const step = linux ? 10 : 40;
  const drawnFor = (page) => q('.ca-pdf-canvas', page).width / rect(page).width;

  const fitted = rect(first).width;
  const sharp = drawnFor(first);
  check('it opens fitted, its pages drawn', percent() === 'Fit' && inked(first) && inked(second), percent());
  check('a plain scroll is the page’s own', !wheel(-step, false) && rect(first).width === fitted);

  // The second page's top, under the pointer.
  stage.scrollTop += rect(second).top - at.y + 60;
  const share = () => ({ x: (at.x - rect(second).left) / rect(second).width, y: (at.y - rect(second).top) / rect(second).height });
  const was = share();
  const word = () => { const r = rect(q('.ca-pdf-text span', second)); const p = rect(second); return { x: (r.left - p.left) / p.width, y: (r.top - p.top) / p.height, w: r.width / p.width }; };
  const link = () => { const r = rect(q('.ca-pdf-link', first)); const p = rect(first); return { x: (r.left - p.left) / p.width, y: (r.top - p.top) / p.height, w: r.width / p.width }; };
  const near = (a, b) => ['x', 'y', 'w'].every((k) => Math.abs(a[k] - b[k]) < 0.006);
  const [wordWas, linkWas, canvasWas] = [word(), link(), q('.ca-pdf-canvas', second).width];
  for (let i = 0; i < 6; i++) wheel(-step, true);
  const is = share();
  const off = Math.hypot((is.x - was.x) * rect(second).width, (is.y - was.y) * rect(second).height);
  check('what’s under the pointer stays there', rect(second).width > fitted * 1.5 && off < 6, `${Math.round(fitted)} to ${Math.round(rect(second).width)}, ${off.toFixed(1)}px off`);
  check('the foot says how far it’s zoomed', /^\d+%$/.test(percent()), percent());
  check('its words and links keep to what’s drawn', near(word(), wordWas) && near(link(), linkWas), JSON.stringify([wordWas, word(), linkWas, link()]));
  const canvas = q('.ca-pdf-canvas', second);
  check('while it’s zoomed a page is as it was drawn, only bigger', canvas.width === canvasWas && Math.abs(rect(canvas).width - rect(second).width) < 1 && inked(second), `${canvasWas} to ${canvas.width}`);

  // Then drawn again as sharp as it was, and at no moment blank.
  let blank = 0;
  await until(() => { if (!inked(second)) blank++; return Math.abs(drawnFor(second) - sharp) < 0.05 && Math.abs(drawnFor(first) - sharp) < 0.05; }, 10000, 'the pages drawn again');
  check('it’s drawn again once the wheel stops, and never blank', blank === 0 && inked(second), blank + ' times blank');
  await until(() => q('.ca-pdf-text span', second), 5000, 'its words again');
  check('and its words are where they were', near(word(), wordWas), JSON.stringify([wordWas, word()]));

  for (let i = 0; i < 80; i++) wheel(-step, true);
  check('300% is the most', percent() === '300%' && q('.ca-fileview-zoom [aria-label="Zoom in"]').disabled, percent());
  for (let i = 0; i < 80; i++) wheel(step, true);
  check('and 50% the least', percent() === '50%' && q('.ca-fileview-zoom [aria-label="Zoom out"]').disabled, percent());
  q('.ca-fileview-zoompct').click();
  await until(() => percent() === 'Fit', 3000, 'fitted again');
  check('its percentage fits it again', Math.abs(rect(first).width - fitted) < 1, String(rect(first).width));
  done();
})().catch(stopped);
