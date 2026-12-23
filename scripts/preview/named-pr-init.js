// A team whose talk names three PRs: one the board lists (its latest open one, which someone else
// opened where there is one), one only GitHub has, and one GitHub won't show you.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.prTab', 'all');
  var now = Date.now();
  function message(id, author, topic, body, ago, link) {
    return {id: id, author: author, at: now - ago * 60000, post: {topic: topic, body: body, reply: null, action: 'discuss', link: link || null, anchor: null, mention: []}};
  }
  var general = {kind: 'channel', name: 'general'};
  var github = {kind: 'pull', repo: 'northwind/shop', number: 418}, hidden = {kind: 'pull', repo: 'kestrel/site', number: 61};
  var view = window.namedTeam = {
    me: 'me', host: 'me', room: 'north', waiting: false, online: true, replicated: true, pending: [],
    members: [{id: 'me', name: 'Alex', comment: true}, {id: 'maya', name: 'Maya', comment: true}],
    channels: ['general'], identity: {owners: {}, requests: [], requesting: null},
    active: ['me', 'maya'].map(function (id) { return {member: id, presence: {looking: null, typing: false}, feed: {worktrees: [], todos: []}}; }),
    includeComputers: true, automatic: {}, sponsors: ['maya'], unread: [], queued: [], localKeys: {}, error: null,
    options: {activity: true, conversations: false, titles: true, todos: false},
    messages: [message('coupons', 'maya', general, 'Gift cards are up', 12, github), message('site', 'maya', general, 'And the site’s form', 8, hidden)]
  };
  var known;
  var board = new Promise(function (resolve) { known = resolve; });
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var value = real(cmd, args, options);
    if (cmd !== 'get_board') return value;
    return value.then(function (b) {
      if (!window.namedPr && b.prs && b.prs.length) {
        var open = b.prs.filter(function (p) { return p.state !== 'merged' && p.state !== 'closed'; });
        var pr = window.namedPr = open.find(function (p) { return !p.mine; }) || open[0];
        view.messages.push(message('listed', 'maya', general, 'Could you look at this one?', 5, {kind: 'pull', repo: pr.repoSlug, number: pr.number}));
        known();
      }
      return b;
    });
  };
  mockInvoke({
    pause_quick_shortcut: null,
    team_counts: function () { return {Northwind: 1}; },
    team_view: function (args) { return args.project !== 'Northwind' ? null : board.then(function () { return JSON.parse(JSON.stringify(view)); }); },
    team_change: function (args) {
      var c = args.change;
      if (c.kind === 'post') view.messages.push({id: 'sent-' + view.messages.length, author: 'me', at: Date.now(), post: c.post});
      if (c.kind === 'seen') view.unread = view.unread.filter(function (id) { return !c.ids.includes(id); });
      return null;
    },
    pr_card: function (args) {
      if (args.repo !== github.repo) return Promise.reject('Could not resolve to a Repository with the name ' + args.repo + '.');
      return {
        key: 'northwind/shop#418', repoSlug: 'northwind/shop', repo: 'shop', project: 'Northwind', number: 418, title: 'Print gift cards at the till',
        url: 'https://github.com/northwind/shop/pull/418', state: 'open', author: 'maya-k', mine: false, reviewRequested: false, head: 'gift-cards', base: 'main',
        checks: {passed: 11, failed: 0, pending: 0, skipped: 0, failing: []}, merge: 'clean', additions: 120, deletions: 8, changedFiles: 6,
        createdAt: now - 864e5, updatedAt: now - 72e5, mergedAt: null, closedAt: null, lanes: [], sessions: [], labels: []
      };
    },
    pr_detail: function () {
      return {bodyHtml: '<p>Codes take a percentage or an amount off the order, before tax. An expired one says so.</p>', mergeable: 'MERGEABLE', commits: 3, reviews: [], requested: [], comments: [], files: [], moreFiles: false};
    }
  });
})();
