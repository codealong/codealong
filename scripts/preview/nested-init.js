// Gives the board the preview shows a family of sessions several deep, for a screenshot of
// Sessions listing each as deep as it is (SessionsView.tsx `treeUnder`): across every project,
// with Started sessions under their session, the most recent session is made idle, the next one
// a session it started, with two helpers of its own, the first with a helper of its own that
// waits on you to allow a call, and the one after that a helper of the first session.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/nested-init.js PREVIEW_NAME=nested scripts/preview.sh sessions
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.setItem('codealong.sessionStarted', 'under');
  var real = window.__TAURI_INTERNALS__.invoke;
  var picked = null;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var own = [];
      board.lanes.forEach(function (l) {
        if (!l.hidden) l.sessions.forEach(function (s) { if (!s.visitor && !s.archived) own.push(s); });
      });
      var mine = own.filter(function (s) { return !s.helper && !s.headless; });
      // The same six on every read of the board, picked by the first.
      picked = picked || mine.sort(function (a, b) { return b.lastActivity - a.lastActivity; }).slice(0, 6).map(function (s) { return s.key; });
      if (picked.length < 6) return board;
      var find = function (key) { return own.filter(function (s) { return s.key === key; })[0]; };
      var now = Date.now();
      var min = 60000;
      var calm = { snoozedUntil: null, stalledSince: null, background: undefined, asks: false, quiet: false, need: undefined };
      var as = function (i, over) { return Object.assign(find(picked[i]), calm, over); };
      var boss = as(0, { status: 'idle', statusSince: now - 20 * min, lastActivity: now - 10 * min, title: 'Plan the billing rewrite' });
      var kid = as(1, { status: 'idle', statusSince: now - 9 * min, lastActivity: now - 9 * min, origin: { key: boss.key, how: 'started' }, title: 'Draft the migration plan' });
      var check = as(2, { status: 'working', statusSince: now - 6 * min, lastActivity: now - min, helper: { parent: kid.key }, title: 'Check the schema diff' });
      as(3, { status: 'needs', statusSince: now - 2 * min, lastActivity: now - 2 * min, helper: { parent: check.key }, need: 'approval', excerpt: 'Bash · `make staging-dry-run`', title: 'Run the staging dry run' });
      as(4, { status: 'working', statusSince: now - 4 * min, lastActivity: now - min, helper: { parent: kid.key }, title: 'Review the rollback steps' });
      as(5, { status: 'working', statusSince: now - 3 * min, lastActivity: now - min, helper: { parent: boss.key }, title: 'Second opinion on naming' });
      board.pinned = [];
      return board;
    });
  };
})();
