// A project both people have checked out. Their sessions and private correspondence
// are distinct, but it is the same pull request. Used only in the headless preview.
(function () {
  function member(id, name) { return { id: id, name: name, comment: true }; }
  function work(id, title, branch) {
    var session = { id: 'session-' + id, title: title, status: id === 'one' ? 'working' : 'idle', at: Date.now(), conversation: true };
    var pr = { number: 84, state: 'open', passed: 4, failed: 0, pending: 1 };
    return { member: id, presence: { looking: null, typing: false }, feed: {
      worktrees: [{ id: id, repo: 'northwind/shop', branch: branch, pr: pr, sessions: [session] }], todos: []
    } };
  }
  var topic = { kind: 'session', owner: 'two', id: 'session-two' };
  var view = {
    includeComputers: true, automatic: {}, sponsors: ['two'], me: 'one', host: 'one', room: 'room', waiting: false, online: true, pending: [],
    members: [member('one', 'Alex'), member('two', 'Sam'), member('three', 'Laptop')],
    identity: {admissions: {one:'first',two:'second',three:'third'},verified: {one:'fc8acff6',two:'7c42e918'},owners: {three: 'two'}, requests: [], requesting: null}, channels: ['general', 'release'],
    active: [work('one', 'Check invoice totals', 'billing'), work('two', 'Handle duplicate payments', 'checkout')],
    messages: [], queued: [], unread: [], options: { activity: true, titles: true, conversations: true, todos: false },
    localKeys: { 'session-one': 'local' }, error: null
  };
  function message(id, author, topic, body, anchor) {
    view.messages.push({ id: id, author: author, at: Date.now(), post: {
      topic: topic, body: body, reply: null, mention: [], link: null, action: 'discuss', anchor: anchor
    } });
  }
  message('first', 'two', topic, 'Could you check the retry case before we merge?', 'turn-two');
  message('response', 'one', topic, 'Yes, I can cover that in the invoice test.', null);
  message('private', 'two', {kind: 'direct', to: 'one'}, 'Private lunch plans', null);
  message('agent-link', 'two', {kind: 'direct', to: 'one'}, 'An agent shared this session.', null);
  view.messages.at(-1).post.link = topic;
  var general = {kind: 'channel', name: 'general'};
  message('hello', 'one', general, 'Could you review the checkout change before we ship?', null);
  view.messages.at(-1).post.link = {kind: 'pull', repo: 'northwind/shop', number: 84};
  view.messages.at(-1).post.mention = ['two'];
  message('yes', 'two', general, 'On it. I’ll check the retry case on my laptop.', null);
  message('react', 'one', general, '👍', null);
  view.messages.at(-1).post.reply = 'yes';
  message('question', 'two', general, 'What if a customer submits the same order twice?', null);
  view.messages.at(-1).post.link = topic;
  message('answer', 'one', general, 'We should add a test for that.', null);
  view.messages.at(-1).post.reply = 'question';
  message('followup', 'two', general, 'I’ll check the receipt number too.', null);
  view.messages.at(-1).post.reply = 'question';
  message('update', 'one', general, 'The invoice change is ready to review.', null);
  view.unread = ['private', 'answer'];
  view.active[1].presence.looking = topic;
  view.active[1].presence.shares = {activity: true, titles: true, conversations: true, files: false, helpers: false, titlesOnly: false, todos: false};
  window.teamFixture = view;
  // Sam's session as Sessions lists it beside yours (fake-tauri.js `teammateLane`), whose
  // discussion Team opens there.
  var lanes = [];
  var built;
  var read = new Promise(function (resolve) { built = resolve; });
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var value = real(cmd, args, options);
    if (cmd !== 'get_board') return value;
    return value.then(function (board) {
      if (!lanes.length) {
        lanes.push(window.teammateLane(window.plainLane(board), {project: 'Kestrel', room: 'room', owner: 'two', person: 'two', name: 'Sam', repo: 'northwind/shop', branch: 'checkout', sessions: [
          ['session-two', 'Handle duplicate payments', 'idle', 3]
        ]}));
        built();
      }
      return board;
    });
  };
  var turns = [
    {id: 'turn-one', agent: false, text: 'Prevent duplicate charges if a customer submits the order twice.'},
    {id: 'turn-two', agent: true, text: 'I added a check for an existing payment before creating a new one. The test now verifies that both requests return the same receipt.'}
  ];
  mockInvoke({
    team_lanes: function () { return read.then(function () { return {people: [{person: 'two', name: 'Sam'}], lanes: lanes, prs: {}}; }); },
    session_page: function (args, next) {
      if (args.key.indexOf('team:') !== 0) return next();
      var at = Date.now() - 600000;
      return {before: null, after: at + 1, items: turns.map(function (t, n) { return {at: at + n, kind: t.agent ? 'agent' : 'you', text: t.text, id: t.id, cursor: at + n, n: n}; })};
    },
    session_newer: function (args, next) { return args.key.indexOf('team:') === 0 ? {before: null, after: args.after, items: []} : next(); },
    team_preview: function () { return {scope: 'approved', feed: view.active[0].feed}; },
    team_view: function () { return JSON.parse(JSON.stringify(view)); },
    team_change: function (args) {
      var c = args.change;
      if (c.kind === 'seen') {
        view.unread = view.unread.filter(function (id) { return !c.ids.includes(id); });
        return wait(150).then(function () { window.teamRead = (window.teamRead || []).concat(c.ids); return null; });
      }
      if (c.kind === 'publish' && c.scope === 'approved') view.options = c.options;
      if (c.kind === 'includeComputers') view.includeComputers = c.enabled;
      if (c.kind === 'directAll') window.teamAudience = c;
      if (c.kind === 'direct') window.teamDirect = c;
      if (c.kind === 'requestIdentity') {
        view.identity.requesting = c.owner;
        return 'abcd-ef01-2345-6789';
      }
      if (c.kind === 'confirmIdentity') {
        view.identity.owners[c.device] = view.me;
        view.identity.requests = [];
      }
      if (c.kind === 'unlinkIdentity') delete view.identity.owners[c.device];
      if (c.kind === 'post' || c.kind === 'direct') view.messages.push({id: 'new-' + view.messages.length, author: view.me, at: Date.now(), post: c.post});
      return null;
    }
  });
  waitFor(function () { return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; }); }).then(function (b) { b.click(); });
})();
