// The Queue page with nothing waiting on you (QueueEnd.tsx), for a screenshot of it: what waits
// on the board has been dealt with, and what's running goes on.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/queue-empty-init.js PREVIEW_NAME=queue-empty scripts/preview.sh queue
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status !== 'working') Object.assign(s, { status: 'idle', raised: undefined });
        });
      });
      board.prs = [];
      board.todoQueue = Object.assign({}, board.todoQueue, { due: [] });
      return board;
    });
  };
})();
