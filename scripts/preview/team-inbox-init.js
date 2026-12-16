// Same channel, member and message ids in different rooms. Every action must
// stay in the room that rendered its button, regardless of the global scope.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var now = Date.now();
  var channel = {kind: 'channel', name: 'general'};
  var dm = {kind: 'direct', to: 'me'};
  function post(id, topic, text, ago, reply, mention) {
    return {id: id, author: 'sam', at: now - ago * 60000,
      post: {topic: topic, body: text, reply: reply || null, action: 'discuss', link: null, anchor: null, mention: mention ? ['me'] : []}};
  }
  function team(name, repo, title, messages, unread) {
    return {
      me: 'me', host: 'me', room: name, waiting: false, online: true, replicated: true, pending: [],
      members: [{id: 'me', name: 'Alex', comment: true}, {id: 'sam', name: 'Sam', comment: false},
        {id: 'maya', name: 'Maya', comment: true}, {id: 'desk', name: 'Mac mini', comment: true}],
      channels: ['general','launches','design'], identity: {owners: {desk: 'me'}, requests: [], requesting: null},
      active: [{member: 'me', presence: {looking: null, typing: false}, feed: {worktrees: [], todos: []}},
        {member: 'desk', presence: {looking: null, typing: false}, feed: {worktrees: [], todos: []}},
        {member: 'sam', presence: {looking: null, typing: false}, feed: {
          worktrees: [{id: 'w', repo: repo, branch: 'main', pr: null,
            sessions: [{id: 's', title: title, status: 'idle', conversation: false, at: now}]}], todos: []}}],
      includeComputers: true, automatic: {desk: 'me'}, sponsors: ['sam', 'maya'],
      messages: messages, unread: unread, queued: [], localKeys: {}, error: null,
      options: {activity: true, conversations: false, titles: true, todos: false}
    };
  }
  var launches = {kind: 'channel', name: 'launches'};
  var design = {kind: 'channel', name: 'design'};
  var views = {
    Northwind: team('north', 'northwind/shop', 'Verify invoice totals', [
      post('early', design, 'The invoice preview fits on a smaller screen now.', 57),
      post('ship', launches, 'I’ll update the release notes after the review.', 32),
      post('private', dm, 'Want to try it with the Mac mini offline too?', 12),
      post('first', channel, 'Can you check the receipt when the order is retried?', 6, null, true)
    ], ['first', 'private']),
    Kestrel: team('bird', 'kestrel/mobile', 'Review account setup', [
      post('private', dm, 'I’ll review the mobile changes this afternoon.', 45),
      post('early', design, 'The new account form is ready to test.', 27),
      post('first', channel, 'I’ll check the setup flow on my laptop.', 20),
      post('ship', launches, 'Can we publish the onboarding guide today?', 8, null, true),
      post('answer', channel, 'The new build works with a fresh account.', 2, 'first')
    ], ['ship', 'answer'])
  };
  views.Northwind.active[2].feed.worktrees.push(
    {id: 'other', repo: 'northwind/shop', branch: 'receipt-preview', pr: null, sessions: []},
    {id: 'detached', repo: 'northwind/payments', branch: null, pr: null, sessions: []});
  views.Northwind.messages[0].author = 'maya';
  views.Kestrel.messages[1].author = 'maya';
  views.Kestrel.messages[3].author = 'maya';
  // A team can arrive from a linked computer before its first local checkout.
  window.addTeamWithoutCheckout = function () {
    views.Orchard = team('unlisted', 'orchard/web', 'Review report',
      [post('first', channel, 'Ready before checkout', 3)], ['first']);
  };
  window.inboxWrites = [];
  window.inboxReads = [];
  mockInvoke({
    pause_quick_shortcut: null,
    team_counts: function () {
      return Object.fromEntries(Object.keys(views).map(function (p) { return [p, views[p].unread.length]; }));
    },
    team_view: function (args) {
      window.inboxReads.push(args);
      return JSON.parse(JSON.stringify(views[args.project] || null));
    },
    team_change: function (args) {
      window.inboxWrites.push(args);
      var view = views[args.project], c = args.change;
      if (!view && c.kind === 'createReplicated' && args.room === null) {
        views[args.project] = team('new', 'atlas/demo', 'New project', [], []);
        return null;
      }
      if (args.room !== view.room) throw Error('Wrong room');
      if (c.kind === 'channel' && view.channels.includes(c.name)) return Promise.reject('Channel already exists');
      if (c.kind === 'seen') view.unread = view.unread.filter(function (id) {return !c.ids.includes(id);});
      if (c.kind === 'direct' || c.kind === 'post') view.messages.push({id:'sent', author:'me', at:Date.now(), post:c.post});
      return null;
    }
  });
  waitFor(function () {
    return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) {return x.textContent === 'Team';});
  }).then(function (b) { b.click(); });
})();
