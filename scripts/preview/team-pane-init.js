// Two teams with a #general each and the same people in both, so their conversations differ only by
// team. Northwind's has old messages saved, and links a PR with a comment on it.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.team-saved.north', JSON.stringify(['old-one', 'old-two']));
  var now = Date.now();
  var general = {kind: 'channel', name: 'general'};
  var pull = {kind: 'pull', repo: 'northwind/shop', number: 84};
  function post(id, topic, text, ago, link) {
    return {id: id, author: 'sam', at: now - ago * 60000,
      post: {topic: topic, body: text, reply: null, action: 'discuss', link: link || null, anchor: null, mention: []}};
  }
  function team(room, worktrees, messages) {
    return {
      me: 'me', host: 'me', room: room, waiting: false, online: true, replicated: true, pending: [],
      members: [{id: 'me', name: 'Alex', comment: true}, {id: 'sam', name: 'Sam', comment: true}],
      channels: ['general'], identity: {owners: {}, requests: [], requesting: null},
      active: [{member: 'me', presence: {looking: null, typing: false}, feed: {worktrees: [], todos: []}},
        {member: 'sam', presence: {looking: null, typing: false}, feed: {worktrees: worktrees, todos: []}}],
      includeComputers: true, automatic: {}, sponsors: ['sam'], messages: messages, unread: [], queued: [], localKeys: {}, error: null,
      options: {activity: true, conversations: false, titles: true, todos: false}
    };
  }
  var talk = [post('old-one', general, 'Older note one', 900), post('old-two', general, 'Older note two', 880)];
  for (var i = 0; i < 24; i++) talk.push(post('said-' + i, general, 'Something said since, number ' + i, 800 - i * 20));
  talk.push(post('pr-comment', pull, 'Does the retry need a test?', 30), post('linked', general, 'The retry change is up', 5, pull));
  var views = {
    Northwind: team('north', [{id: 'w', repo: 'northwind/shop', branch: 'retry', sessions: [],
      pr: {number: 84, state: 'open', passed: 4, failed: 0, pending: 0}}], talk),
    Kestrel: team('bird', [], [post('hello', general, 'The onboarding guide is up', 3)])
  };
  window.paneWrites = [];
  mockInvoke({
    pause_quick_shortcut: null,
    team_counts: function () { return {Northwind: 0, Kestrel: 0}; },
    team_view: function (args) { return JSON.parse(JSON.stringify(views[args.project] || null)); },
    team_change: function (args) {
      window.paneWrites.push(args);
      if (args.change.kind === 'post') views[args.project].messages.push({id: 'sent-' + window.paneWrites.length, author: 'me', at: Date.now(), post: args.change.post});
      return null;
    }
  });
  waitFor(function () {
    return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; });
  }).then(function (b) { b.click(); });
})();
