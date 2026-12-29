// A teammate whose shared session opened a PR on the board and works on `main` by now, and who
// shares another on one of your own PRs, for PRs (sharing/teamlanes.rs `TeamLanes::prs`). Which PRs
// they are is `window.teamPrs`: `theirs`, the first open one that isn't yours, and `yours`, an open
// one of yours with a session here.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'prs');
  localStorage.setItem('codealong.prTab', 'all');
  localStorage.setItem('codealong.prRows', 'two');
  localStorage.removeItem('codealong.session-whose');
  var now = Date.now();
  var answer = null;
  var built;
  var read = new Promise(function (resolve) { built = resolve; });
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var value = real(cmd, args, options);
    if (cmd !== 'get_board') return value;
    return value.then(function (board) {
      if (answer) return board;
      var open = (board.prs || []).filter(function (p) { return p.state !== 'merged' && p.state !== 'closed'; });
      var theirs = open.filter(function (p) { return !p.mine; })[0];
      var yours = open.filter(function (p) { return p.mine && p.sessions.length > 0; })[0];
      window.teamPrs = { theirs: theirs, yours: yours };
      var pr = theirs || yours;
      if (!pr) return board;
      var lane = window.teammateLane(window.plainLane(board), {project: pr.project, room: 'r1', owner: 'laptop', person: 'sam', name: 'Sam', repo: pr.repoSlug, branch: 'main', sessions: [
        ['opened', 'Back off between failed charges', 'working', 4, null, null, {emoji: '🔁', name: 'loop'}],
        ['helped', 'Check the retry copy', 'working', 9, null]
      ]});
      var prs = {};
      if (theirs) prs[theirs.key.toLowerCase()] = [{key: lane.sessions[0].key, lane: lane.id}];
      if (yours) prs[yours.key.toLowerCase()] = [{key: lane.sessions[1].key, lane: lane.id}];
      answer = {people: [{person: 'sam', name: 'Sam'}], lanes: [lane], prs: prs};
      built();
      return board;
    });
  };
  mockInvoke({
    team_counts: {},
    team_lanes: function () { return read.then(function () { return answer; }); },
    team_view: function () { return null; },
    session_page: function (args, next) {
      if (args.key.indexOf('team:') !== 0) return next();
      var at = now - 20 * 60000;
      return {before: null, after: at + 60000, items: [
        {at: at, kind: 'you', text: 'Charges that fail are retried at once. Wait longer between each try.', cursor: at, n: 0},
        {at: at + 60000, kind: 'agent', text: 'Each retry now waits twice as long as the last, up to an hour, and the PR is open.', cursor: at + 60000, n: 1}
      ]};
    },
    session_newer: function (args, next) {
      if (args.key.indexOf('team:') !== 0) return next();
      return {before: null, after: args.after, items: []};
    }
  });
})();
