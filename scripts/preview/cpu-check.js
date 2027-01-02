// Checks what uses the CPU (src/cpu.ts) where it shows, with the stub's figures (fake-tauri.js
// `sampleCpu`): the heartbeat's card lists the sessions that use the most and then the rest, in
// columns that line up, and a click on one shows it; a row says it from half a core up; Sessions
// sorted by CPU has the one that uses the most first under each heading, with the figure as its
// last column; and a session's header says it, with what it runs on a card under the pointer.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/cpu-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=980,700 PREVIEW_PLATFORM=linux scripts/preview.sh sessions '' scripts/preview/cpu-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/cpu-check.js
(async function () {
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var leave = function (el) { el.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body })); };
  var box = function (el) { return el.getBoundingClientRect(); };
  var row = function (title) { return all('.ca-lane.is-agent').find(function (r) { return (q('.ca-agentline-title', r) || {}).textContent === title; }); };
  var inside = function (r) { return r.left >= 0 && r.top >= 0 && r.right <= window.innerWidth && r.bottom <= window.innerHeight; };

  say('cpu check: waiting for the rows');
  try {
    var use = await window.__TAURI_INTERNALS__.invoke('cpu_use');
    var heavy = use.sessions[0];
    await until(function () { return all('.ca-rowcpu').length > 0; }, 20000, 'no row that says what it uses');

    var lot = use.sessions.filter(function (s) { return s.cores >= 0.5 && row(s.title); });
    check('a row says it from half a core up', lot.length > 0 && lot.every(function (s) { return (q('.ca-rowcpu', row(s.title)) || {}).textContent === s.cores.toFixed(1) + ' cores'; }), all('.ca-rowcpu').map(function (w) { return w.textContent; }).join());
    check('and no other', all('.ca-rowcpu').length === lot.length, all('.ca-rowcpu').length + ' of ' + lot.length);

    enter(q('.ca-statusbar-end .ca-pulse'));
    var list = await until(function () { return q('.ca-pulsecard .ca-cpu'); }, 8000, 'nothing of the CPU on the heartbeat’s card');
    var names = Array.from(list.querySelectorAll('.ca-cpu-session, .ca-cpu-name')).map(function (n) { return n.textContent; });
    check('the heartbeat’s card names the five sessions that use the most, then the rest', names.slice(0, 5).join() === use.sessions.slice(0, 5).map(function (s) { return s.title; }).join() && /^2 other sessions,Codealong,Docker,(macOS|The system) and other apps$/.test(names.slice(5).join()), names.join(' | '));
    var figures = Array.from(list.querySelectorAll('.ca-cpu-cores'));
    var bars = Array.from(list.querySelectorAll('.ca-meter-track'));
    check('its figures and bars line up', figures.every(function (f) { return Math.abs(box(f).right - box(figures[0]).right) < 0.5; }) && bars.every(function (b) { return Math.abs(box(b).left - box(bars[0]).left) < 0.5 && box(b).width > 40; }), '');
    var card = q('.ca-pulsecard');
    check('the card is inside the window, and nothing in it is wider than it', inside(box(card)) && card.scrollWidth <= card.clientWidth, JSON.stringify(box(card)));
    list.querySelector('.ca-cpu-session').click();
    await until(function () { return !q('.ca-pulsecard'); }, 3000, 'the card stayed');
    var asked = last('show_main');
    check('a click on one shows it', !!asked && asked.reveal.kind === 'session' && asked.reveal.key === heavy.key, JSON.stringify(asked));

    // The list is one project's, and the card the whole machine's.
    heavy = use.sessions.find(function (s) { return row(s.title); });
    q('.ca-viewmenu-btn').click();
    var sort = await until(function () { return all('.ca-viewmenu-seg button').find(function (b) { return b.textContent.trim() === 'CPU'; }); }, 3000, 'no CPU in Sort');
    sort.click();
    await until(function () { return all('.ca-rowcpu').length === 0; }, 5000, 'the rows still say it in words');
    check('the View button says how it’s sorted', /by CPU/.test(q('.ca-viewmenu-btn').textContent), q('.ca-viewmenu-btn').textContent);
    q('.ca-viewmenu-btn').click();
    var column = await until(function () { var r = row(heavy.title); return r && q('.ca-seg-age', r).textContent === heavy.cores.toFixed(1) && q('.ca-seg-age', r); }, 5000, 'its row’s last column doesn’t say it');
    check('the last column has the figure', box(column).width > 0, '');
    var working = use.sessions.filter(function (s) { return row(s.title); }).map(function (s) { return [s.cores, box(row(s.title)).top, row(s.title).parentElement]; });
    check('the one that uses the most comes first under its heading', working.every(function (a) { return a[2] !== working[0][2] || a[1] >= working[0][1]; }), JSON.stringify(working.map(function (w) { return w.slice(0, 2); })));

    row(heavy.title).dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    var words = await until(function () { return q('.ca-sessinsp-cpu'); }, 8000, 'nothing in the session’s header');
    check('a session’s header says it', words.textContent === heavy.cores.toFixed(1) + ' cores', words.textContent);
    enter(words);
    var runs = await until(function () { return q('.ca-cpucard'); }, 5000, 'no card over it');
    check('with what it runs on a card', Array.from(runs.querySelectorAll('.ca-cpu-name')).map(function (n) { return n.textContent; }).join() === 'vitest,Short commands,Claude Code', runs.textContent);
    check('inside the window', inside(box(runs)), JSON.stringify(box(runs)));
    leave(words);
  } catch (e) {
    check('ran to the end', false, stopped(e));
  }
  done();
})();
