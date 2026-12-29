// Two teammates beside your own sessions, under All projects. Sam shares from a linked computer
// (`laptop`) in Kestrel, a session with a helper under it; Maya from Northwind. Their worktrees are
// lanes as the engine makes them (fake-tauri.js `teammateLane`). A teammate's conversation is read through `session_page` with its
// team key, and Sam's already has a comment from Alex.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  var now = Date.now();
  var views = {};
  var lanes = [];
  var people = [];
  var built;
  var read = new Promise(function (resolve) { built = resolve; });
  window.teamReads = [];
  window.teamPosts = [];

  function view(project, owner, person, name) {
    var owners = {};
    if (person !== owner) owners[owner] = person;
    var v = views[project] = {
      me: 'me', host: 'me', room: project, waiting: false, online: true, channels: ['general'], pending: [],
      members: [{id: 'me', name: 'Alex', comment: true}, {id: person, name: name, comment: true}],
      identity: {owners: owners, requests: [], requesting: null},
      messages: [], queued: [], unread: [], localKeys: {}, error: null,
      options: {activity: true, titles: true, conversations: true, todos: false, helpers: false, agentLinks: false},
      active: [{member: owner, presence: {looking: null, typing: false}, feed: {worktrees: [], todos: []}}]
    };
    if (person !== owner) v.members.push({id: owner, name: 'Laptop', comment: true});
    people.push({person: person, name: name});
    return v;
  }

  // The teams are there from the start, as Team reads them before the board is in.
  view('Kestrel', 'laptop', 'sam', 'Sam');
  view('Northwind', 'maya', 'maya', 'Maya');
  views.Kestrel.messages.push({id: 'c1', author: 'me', at: now - 90000,
    post: {topic: {kind: 'session', owner: 'laptop', id: 's'}, body: 'Does this cover the invite step too?', anchor: null, reply: null, mention: [], link: null, action: 'discuss'}});
  // Maya shares her session without its conversation, and has said something about it you haven't read.
  views.Northwind.messages.push({id: 'mc1', author: 'maya', at: now - 120000,
    post: {topic: {kind: 'session', owner: 'maya', id: 's'}, body: 'Totals match the ledger now.', anchor: null, reply: null, mention: [], link: null, action: 'discuss'}});
  views.Northwind.unread = ['mc1'];

  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var value = real(cmd, args, options);
    if (cmd !== 'get_board') return value;
    return value.then(function (board) {
      if (!lanes.length) {
        var template = window.plainLane(board);
        lanes.push(window.teammateLane(template, {project: 'Kestrel', room: 'Kestrel', owner: 'laptop', person: 'sam', name: 'Sam', repo: 'kestrel/mobile', branch: 'onboarding', sessions: [
          ['s', 'Review account setup', 'working', 1, null, null, {picture: 'spool.png', emoji: '🧵', name: 'spool'}],
          ['helper', 'Check sign-in on mobile', 'idle', 2, 'Waiting on Sam', 's']
        ]}));
        lanes.push(window.teammateLane(template, {project: 'Northwind', room: 'Northwind', owner: 'maya', person: 'maya', name: 'Maya', repo: 'northwind/shop', branch: 'billing', sessions: [
          ['s', 'Verify invoice totals', 'idle', 9, 'Finished, for Maya to look at', null, {emoji: '🧾', name: 'receipt'}]
        ]}));
        built();
      }
      board.lanes.forEach(function (l) {
        var v = views[l.project];
        if (!window.mineTarget && l.project === 'Northwind' && l.sessions.length) {
          window.mineTarget = {kind: 'session', laneId: l.id, key: l.sessions[0].key};
        }
        if (v) l.sessions.forEach(function (s) { v.localKeys['local-' + s.key] = s.key; });
      });
      return board;
    });
  };
  mockInvoke({
    team_counts: {Kestrel: 0, Northwind: 0},
    team_lanes: function (args) {
      return read.then(function () {
        var shown = lanes.filter(function (l) { return !args.project || args.project === l.project; });
        return {people: people, lanes: shown, prs: {}};
      });
    },
    team_view: function (args) { return views[args.project] || null; },
    session_page: function (args, next) {
      if (args.key.indexOf('team:') !== 0) return next();
      window.teamReads.push(args);
      if (args.key === 'team:Northwind:maya:s') return Promise.reject('Conversation unavailable.');
      var at = now - 5 * 60000;
      return {before: null, after: at + 60000, items: [
        {at: at, kind: 'you', text: 'Set up the account flow end to end', cursor: at, n: 0},
        {at: at + 60000, kind: 'agent', text: 'The account flow is wired up: sign-up, verification and the first project.', cursor: at + 60000, n: 1}
      ]};
    },
    session_newer: function (args, next) {
      if (args.key.indexOf('team:') !== 0) return next();
      return {before: null, after: args.after, items: []};
    },
    team_change: function (args) {
      window.teamPosts.push(args);
      if (args.change.kind === 'seen') views[args.project].unread = views[args.project].unread.filter(function (id) { return args.change.ids.indexOf(id) < 0; });
      if (args.change.kind === 'post') {
        // A post takes a moment to go, as a team's host takes it.
        return wait(400).then(function () {
          views[args.project].messages.push({id: 'c' + (views[args.project].messages.length + 1), author: 'me', at: Date.now(), post: args.change.post});
          return null;
        });
      }
      return null;
    }
  });
})();
