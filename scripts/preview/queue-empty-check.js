// Checks the main window's Queue page with nothing waiting on you (QueuePage.tsx, QueueEnd.tsx) on
// the made-up Mac: it says so in the middle of the page, whose whole width it has, no list of what's
// running beside it and no card; how many sessions are at work is counted, a light going round for
// each, over the way to all of them, and the foot leaves that count to it. The first thing to wait
// takes its place, a row and its card, and once it's gone the page says so again. The button shows
// Sessions. A short window still has all of it, the tip too.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-empty-check.js
// @fixture-run: PREVIEW_SIZE=980,600 PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-empty-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var real = window.__TAURI_INTERNALS__.invoke;
  var board = null;
  var asker = null;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      if (board) return board;
      b.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'working') return;
          if (!asker && s.status === 'needs' && s.asks && !l.device) asker = s;
          Object.assign(s, { status: 'idle', raised: undefined });
        });
      });
      b.prs = [];
      b.todoQueue = Object.assign({}, b.todoQueue, { due: [] });
      board = b;
      return b;
    });
  };
  /** The one that asked has `status`, as the engine says it. */
  var put = function (status) {
    asker.status = status;
    asker.statusSince = Date.now();
    board = JSON.parse(JSON.stringify(board));
    board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === asker.key) asker = s; }); });
    window.__emit('board', board);
  };
  var end = function () { return q('.ca-queue .ca-queue-end'); };
  var rows = function () { return all('.ca-queuerow'); };
  var box = function (el) { return el.getBoundingClientRect(); };
  var working = function () { return Number((q('.ca-queue-end-working b') || {}).textContent); };

  say('queue empty check: waiting for the page');
  /** The rings have come in: only what goes round for good is still running. */
  var settled = function () { return all('.ca-orbit').every(function (o) { return getComputedStyle(o).opacity === '1' && getComputedStyle(o).scale === 'none'; }); };
  until(function () { return end() && q('.ca-queue-end .ca-tip') && asker && settled(); }, 20000, 'the end of what waits, with its tip and its rings')
    .then(function () {
      check('nothing waits, so no row and no card', rows().length === 0 && !q('.ca-waiting') && all('.ca-queue-end').length === 1, rows().length + ' rows');
      check('it says so', q('.ca-queue-end-title').textContent === 'Nothing waits on you', q('.ca-queue-end-title').textContent);
      var page = box(q('.ca-queue'));
      var at = box(end());
      check('the page has the card’s room too', Math.abs(page.right - (innerWidth - 8)) <= 1 && getComputedStyle(q('.ca-queue')).borderTopRightRadius !== '0px', page.right + ' of ' + innerWidth);
      check('it’s in the middle of it', Math.abs((at.left + at.right) / 2 - (page.left + page.right) / 2) <= 8, at.left + '–' + at.right + ' in ' + page.left + '–' + page.right);
      var body = q('.ca-queue .ca-board-body');
      check('all of it shows, with nothing to scroll', [body, end()].every(function (e) { return e.scrollHeight <= e.clientHeight + 1; }), body.scrollHeight + ' in ' + body.clientHeight + ', ' + end().scrollHeight + ' in ' + end().clientHeight);
      // The rings hold 12 (QueueEnd.tsx `RINGS`).
      check('the sessions at work are counted, a light for each', working() > 1 && all('.ca-orbit > i').length === Math.min(working(), 12), working() + ' at work, ' + all('.ca-orbit > i').length + ' lights');
      check('the foot leaves that count to it', !/working/.test((q('.ca-queue-foot') || {}).textContent || ''), (q('.ca-queue-foot') || {}).textContent);
      put('needs');
      return until(function () { return rows().length === 1 && q('.ca-waiting .ca-sessinsp-title, .ca-waiting .ca-panelhead-name'); }, 5000, 'the one that asks, and its card');
    })
    .then(function () {
      check('the first to wait takes its place, its card beside it', !end() && !q('.ca-queue.is-alone') && box(q('.ca-queue')).right <= box(q('.ca-waiting')).left + 1, box(q('.ca-queue')).right + ' ' + box(q('.ca-waiting')).left);
      board.lanes.forEach(function (l) { l.sessions = l.sessions.filter(function (s) { return s.key !== asker.key; }); });
      window.__emit('board', JSON.parse(JSON.stringify(board)));
      return until(function () { return end() && !q('.ca-waiting'); }, 5000, 'the end again');
    })
    .then(function () {
      check('once it’s gone the page says so again', rows().length === 0 && !!q('.ca-queue.is-alone'));
      check('its button says where it goes', /View all sessions$/.test(q('.ca-queue-end-sessions').textContent), q('.ca-queue-end-sessions').textContent);
      q('.ca-queue-end-sessions').click();
      return until(function () { return !q('.ca-queue') && q('.ca-board[aria-label="Sessions"]'); }, 5000, 'Sessions');
    })
    .then(function () { check('and shows Sessions', true); })
    .then(done, stopped);
})();
