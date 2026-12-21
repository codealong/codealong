// A team where Sam's computer offers a bot, Triage, which has already answered in #general,
// and Maya's offers one, Deploys, which only her own conversations can ask. Used only in the
// headless preview (team-bots-check.js).
(function () {
  function member(id, name) { return { id: id, name: name, comment: true }; }
  function at(id, bots) {
    return { member: id, presence: { looking: null, typing: false, bots: bots }, feed: { worktrees: [], todos: [] } };
  }
  var general = { kind: 'channel', name: 'general' };
  var view = {
    includeComputers: true, automatic: {}, sponsors: [], me: 'one', host: 'one', room: 'room', waiting: false, online: true, pending: [],
    members: [member('one', 'Alex'), member('two', 'Sam'), member('three', 'Maya')],
    identity: { owners: {}, requests: [], requesting: null, verified: {} }, channels: ['general'],
    active: [at('one', []), at('two', [{ id: '0123456789abcdef0123456789abcdef', name: 'Triage', emoji: '🦉' }]),
      at('three', [{ id: 'fedcba9876543210fedcba9876543210', name: 'Deploys' }])],
    messages: [], queued: [], unread: [], options: { activity: true, titles: true, conversations: true, todos: false },
    localKeys: {}, error: null
  };
  var now = Date.now();
  function message(id, author, topic, body, extra) {
    var m = { id: id, author: author, at: now - 60000 + view.messages.length, post: {
      topic: topic, body: body, reply: null, mention: [], link: null, action: 'discuss', anchor: null
    } };
    Object.assign(m.post, extra || {});
    view.messages.push(m);
  }
  message('ask', 'one', general, '@Triage did the retry test land?');
  message('answer', 'two', general, 'It did, in checkout_test.', { reply: 'ask', mention: ['one'], anchor: 'codealong.bot/1/0123456789abcdef0123456789abcdef/Triage' });
  message('pr', 'two', { kind: 'pull', repo: 'northwind/shop', number: 84 }, 'Ready for a look.');
  view.unread = ['answer'];
  window.teamFixture = view;
  mockInvoke({
    team_lanes: function () { return { people: [], lanes: [] }; },
    team_view: function () { return JSON.parse(JSON.stringify(view)); },
    team_change: function (args) {
      var c = args.change;
      if (c.kind === 'seen') { view.unread = view.unread.filter(function (id) { return !c.ids.includes(id); }); return null; }
      if (c.kind === 'post' || c.kind === 'direct') {
        window.teamPosted = c;
        view.messages.push({ id: 'new-' + view.messages.length, author: view.me, at: Date.now(), post: c.post });
      }
      return null;
    }
  });
  waitFor(function () { return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; }); }).then(function (b) { b.click(); });
})();
