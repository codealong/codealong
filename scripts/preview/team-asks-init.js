// Has a teammate's agent ask you about the board's first open PR (`PrItem.teamAsks`), for a
// screenshot of it: over its box in the waiting window and the PR's panel, and as its pill in the
// PRs view. No session waits on you, so the PR is the first that does.
//   PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_NAME=team-asks scripts/preview.sh waiting
//   PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_NAME=team-asks scripts/preview.sh waiting
(function () {
  var real = window.__TAURI_INTERNALS__.invoke;
  // What's asked, less what's been put away with Done, as the engine has it.
  window.teamAsks = [
    { id: 'q1', project: 'Northwind', from: 'Sam', text: 'Is five retries right for the payment webhook? The provider backs off for an hour after the fourth, so I’d stop at three unless you know why it’s five.', at: Date.now() - 9 * 60e3 },
  ];
  var ended = function (x) { return x.state === 'merged' || x.state === 'closed'; };
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'team_asks_done') {
      (window.__calls = window.__calls || []).push([cmd, args]);
      window.teamAsks = window.teamAsks.filter(function (a) { return args.ids.indexOf(a.id) < 0; });
      return Promise.resolve(null);
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.todoQueue = { due: [], ready: [] };
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) { if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle'; });
      });
      var asked = (board.prs || []).filter(function (x) { return !ended(x) && !x.mine; })[0] || (board.prs || [])[0];
      board.prs = (board.prs || []).map(function (x) {
        var none = Object.assign({}, x, { reviewRequested: false, waitsToMerge: false });
        // One an agent of yours is still reviewing: that holds a review asked of you, never this.
        return x !== asked ? none : Object.assign(none, { state: 'open', mine: false, author: 'sam', snoozedUntil: null, mergedAt: null, closedAt: null, lastReview: null,
          autoReview: { stage: 'reviewing', head: x.headOid || 'c0ffee1', at: Date.now() - 60e3, rounds: 1, holds: true }, teamAsks: window.teamAsks.slice() });
      });
      window.askedPr = asked && asked.number;
      return board;
    });
  };
})();
