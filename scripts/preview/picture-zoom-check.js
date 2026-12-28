// Checks zooming a picture in the file preview (ui/filePreview/usePictureZoom.ts), over
// PREVIEW_FILES' sample: ⌘-scroll grows it from the size it's fitted at with what's under the
// pointer staying there, a plain scroll only moves it, the buttons to the next picture keep their
// place over it, the foot says how far it's zoomed, and scrolling back out fits it again.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/picture-zoom-check.js
// @fixture-run: PREVIEW_PLATFORM=linux PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/picture-zoom-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  const linux = window.__CODEALONG_PLATFORM__ === 'linux';
  const lanes = (await (await fetch('./board.json')).json()).lanes.filter((l) => !l.hidden && l.sessions.length > 0);
  const session = lanes[0].sessions[0].key;
  const row = await until(() => q('[id$="::' + session + '"]'), 20000, 'the session');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => q('[data-shows-session="' + session + '"] .ca-fileschip'), 15000, 'the header’s files')).click();
  (await until(() => all('.ca-fileview-pick').find((r) => /^07-drawing/.test(r.textContent)), 10000, 'the picture in the list')).click();
  const pic = await until(() => { const p = q('.ca-fileview-pic'); return /^07-drawing/.test(q('.ca-fileview-title').textContent) && p && p.complete && p.naturalWidth > 0 && p; }, 10000, 'the picture');
  await until(() => q('.ca-fileview-turn'), 10000, 'the way to the next picture');
  const stage = q('.ca-fileview-stage');
  const rect = (el) => el.getBoundingClientRect();
  const size = () => all('.ca-fileview-ways [aria-checked="true"]').map((b) => b.textContent).join();
  const foot = () => q('.ca-fileview-ways').textContent;
  // Three quarters along the stage and a quarter down it.
  const at = { x: rect(stage).left + rect(stage).width * 0.75, y: rect(stage).top + rect(stage).height * 0.25 };
  const under = () => ({ x: (at.x - rect(pic).left) / rect(pic).width, y: (at.y - rect(pic).top) / rect(pic).height });
  const wheel = (deltaY, zooms) => {
    const e = new WheelEvent('wheel', { deltaY, metaKey: zooms && !linux, ctrlKey: zooms && linux, clientX: at.x, clientY: at.y, bubbles: true, cancelable: true });
    pic.dispatchEvent(e);
    return e.defaultPrevented;
  };
  // Ctrl and the wheel is a pinch too, four times as quick.
  const step = linux ? 10 : 40;

  // A picture that's kept shows as soon as it's drawn, a moment before its wheel is heard. Out from
  // fitted, it stays so.
  await until(() => wheel(step, true), 5000, 'the wheel heard');
  const fitted = rect(pic).width;
  check('it opens fitted', size() === 'Fit' && fitted < pic.naturalWidth, `${fitted} of ${pic.naturalWidth}`);
  check('a plain scroll is the page’s own', !wheel(-step, false) && rect(pic).width === fitted);
  wheel(-1, true);
  check('it grows from the size it’s fitted at', rect(pic).width > fitted && rect(pic).width < fitted * 1.05, `${fitted} to ${rect(pic).width}`);
  // Until it's bigger than its stage it's in the middle; from there what's under the pointer stays.
  for (let i = 0; i < 40 && (stage.scrollWidth <= stage.clientWidth + 200 || stage.scrollHeight <= stage.clientHeight + 200); i++) wheel(-step, true);
  const was = under();
  const before = rect(pic).width;
  for (let i = 0; i < 6; i++) wheel(-step, true);
  const is = under();
  const off = Math.hypot((is.x - was.x) * rect(pic).width, (is.y - was.y) * rect(pic).height);
  check('what’s under the pointer stays there', rect(pic).width > before * 1.5 && off < 8, `${Math.round(before)} to ${Math.round(rect(pic).width)}, ${off.toFixed(1)}px off`);
  const percent = Math.round((rect(pic).width / pic.naturalWidth) * 100);
  check('the foot says how far it’s zoomed', size() === '' && foot().startsWith(percent + '%'), foot() + ' at ' + percent);
  const [prev, next] = all('.ca-fileview-turn').map(rect);
  check('the ways to the next picture keep their place', Math.abs(prev.left - rect(stage).left - 10) < 1 && Math.abs(rect(stage).right - next.right - 10) < 1, `${prev.left}, ${next.right} in ${rect(stage).left}–${rect(stage).right}`);
  const box = rect(q('.ca-fileview'));
  check('the preview keeps its own size', rect(q('.ca-fileview-foot')).bottom <= box.bottom + 1 && rect(stage).right <= box.right + 1);

  all('.ca-fileview-ways [role="radio"]')[1].click();
  await until(() => size() === '100%', 3000, '100%');
  check('100% is its own size', Math.abs(rect(pic).width - pic.naturalWidth) < 1, String(rect(pic).width));
  for (let i = 0; i < 60; i++) wheel(step, true);
  check('scrolled out it fits again', size() === 'Fit' && Math.abs(rect(pic).width - fitted) < 1, `${size()} ${rect(pic).width}`);
  done();
})().catch(stopped);
