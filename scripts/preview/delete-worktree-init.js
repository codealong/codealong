// Opens Delete worktree (ui/DeleteWorktreeDialog.tsx) from File › Clean up worktrees…, on the
// oldest worktree the check keeps, on the made-up Mac as clean-up-worktrees-init.js leaves it:
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/delete-worktree-init.js PREVIEW_NAME=delete-worktree scripts/preview.sh
(function () {
  var DAY = 864e5;
  // Days unused, and what the check keeps it for, by worktree.
  var left = { 'old-nav': [15], flags: [12], billing: [9], 'tidy-imports': [10, '2 uncommitted files, 1 commit on no remote'], 'fix-dates': [21, '1 commit on no remote'] };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        var was = left[l.callsign];
        if (!was) return;
        l.lastActivity = Date.now() - was[0] * DAY;
        l.sessions.forEach(function (s) { s.live = false; });
        l.cleanup = was[1] ? { ok: false, why: was[1] } : { ok: true };
      });
      return board;
    });
  };
  var open = function () {
    if (!document.querySelector('.ca-side-config')) return void setTimeout(open, 50);
    window.__emit('clean-up-worktrees', null);
    until(function () {
      return all('.ca-cleanup-list-dialog button').filter(function (b) { return b.textContent.trim() === 'Delete…'; })[0];
    }, 5000, 'Delete… on a kept worktree').then(function (b) { b.click(); });
  };
  open();
})();
