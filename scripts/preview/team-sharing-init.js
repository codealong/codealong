// Alex's team on Kestrel, for its settings: what this computer shares is a few sessions in many
// worktrees, as on a machine where most worktrees stand idle, and what `team_preview` answers goes
// by the options it's asked about, as the engine's does (sharing.rs `project_view`). Used only in
// the headless preview (team-sharing-check.js), and for screenshots of Team settings:
// PREVIEW_INIT=scripts/preview/team-sharing-init.js, with the tab to show in `window.TEAM_TAB`.
(function () {
  var now = Date.now();
  function member(id, name) { return { id: id, name: name, comment: true }; }
  function session(id, title, status, mins, more) { return Object.assign({ id: id, title: title, status: status, at: now - mins * 60000, conversation: true }, more); }
  function pr(number, state, passed, failed, pending) { return { number: number, state: state, passed: passed, failed: failed, pending: pending }; }
  function tree(id, repo, branch, pull, sessions) { return { id: id, repo: 'kestrel/' + repo, branch: branch, pr: pull, sessions: sessions }; }
  // `helper`, `bot`, `ofBot` and `kept` (on a protected account) say which choice lists it; the
  // engine never sends them.
  var work = [
    tree('w1', 'storefront', 'invoice-totals', pr(84, 'open', 4, 0, 1), [
      session('s1', 'Fix the invoice totals', 'working', 1, { emblem: { emoji: '🧾' } }),
      session('s2', 'Check totals in every currency', 'working', 3, { parent: 's1', helper: true })
    ]),
    tree('w2', 'storefront', 'checkout-retries', pr(91, 'open', 3, 1, 0), [session('s3', 'Retry a failed charge once', 'needs', 12, { emblem: { emoji: '💳' } })]),
    tree('w3', 'storefront', 'rotate-keys', null, [session('s4', 'Rotate the staging API keys', 'idle', 55, { kept: true })]),
    tree('w4', 'storefront', 'gift-cards', null, [session('s5', 'Plan gift cards for the holidays', 'idle', 240, { emblem: { emoji: '🎁' } })]),
    tree('w5', 'docs', 'api-guide', pr(17, 'draft', 2, 0, 0), [session('s6', 'Write the API guide’s first chapter', 'idle', 90, { emblem: { emoji: '📘' } })]),
    tree('w6', 'docs', 'issue-sorting', null, [
      session('s7', 'Sort the new issues', 'idle', 30, { bot: true, emblem: { emoji: '🗂️' } }),
      session('s8', 'Reproduce the rounding bug', 'working', 2, { parent: 's7', ofBot: true })
    ])
  ];
  ['main', 'search-index', 'old-banner', 'tax-rounding', 'webhook-logs', 'cart-tests', 'image-sizes', 'login-copy', 'refund-emails', 'faster-builds', 'dark-mode', 'print-styles', 'empty-cart', 'address-form']
    .forEach(function (branch, n) { work.push(tree('i' + n, n % 4 ? 'storefront' : 'docs', branch, n === 3 ? pr(63, 'merged', 5, 0, 0) : null, [])); });
  var todos = [{ id: 't1', title: 'Pick a date for the gift card launch', done: false }, { id: 't2', title: 'Ask the bank about refund limits', done: false }, { id: 't3', title: 'Remove the old banner', done: true }];
  // `next` is what approving would share: `teamNewRepo`, one the project took in since, is in it
  // and not in what's shared until it's approved.
  // How much of bots and protected accounts goes by the engine's rules (sharing.rs `bot_level`,
  // `shared_sessions`, `named_sessions`).
  function level(o, of) { var l = o[of] || (o.titlesOnly ? 'titles' : 'off'); return l === 'titles' && !o.titles ? 'off' : l; }
  function whole(s, o) {
    if (s.kept) return level(o, 'protected') === 'all' && view.boundaries.some(function (b) { return b.shared; });
    if (s.ofBot) return level(o, 'bots') === 'all' && o.helpers;
    return s.bot ? level(o, 'bots') === 'all' : !s.helper || o.helpers;
  }
  function named(s, o) {
    if (!o.titles) return false;
    if (s.kept) return level(o, 'protected') !== 'off';
    return s.bot ? !!o.bots && level(o, 'bots') !== 'off' : !!s.ofBot && level(o, 'bots') !== 'off';
  }
  function feedOf(o, next) {
    if (!o.activity) return { worktrees: [], todos: [], prs: [] };
    return {
      worktrees: work.map(function (w) {
        return Object.assign({}, w, { sessions: w.sessions.filter(function (s) { return whole(s, o) || named(s, o); }).map(function (s) {
          return { id: s.id, status: s.status, at: s.at, parent: s.parent, title: o.titles ? s.title : null, conversation: whole(s, o) && o.conversations, emblem: o.titles && whole(s, o) ? s.emblem : undefined };
        }) });
      }).concat(window.teamNewRepo && next ? [tree('n1', window.teamNewRepo, 'main', null, [])] : []),
      todos: o.todos ? todos : [], prs: []
    };
  }
  function shares(over) { return Object.assign({ activity: true, titles: true, conversations: true, files: false, helpers: true, titlesOnly: true, bots: 'titles', protected: 'off', todos: false }, over); }
  function at(id, feed, over) { return { member: id, presence: { looking: null, typing: false, shares: shares(over) }, feed: feed }; }
  var options = Object.assign({ activity: true, titles: true, conversations: true, files: false, helpers: false, titlesOnly: false, todos: false, agentLinks: false, agentAsks: true }, window.TEAM_OPTIONS);
  var view = {
    includeComputers: true, automatic: { studio: 'alex' }, sponsors: [], me: 'alex', host: 'alex', room: 'kestrel', waiting: false, online: true, replicated: true, pending: [],
    members: [member('alex', 'Alex Kim'), member('sam', 'Sam Reyes'), member('samair', 'Sam’s laptop'), { id: 'priya', name: 'Priya Nair', comment: false }, member('studio', 'Studio')],
    identity: { admissions: {}, verified: { alex: 'fc8acff6', sam: '7c42e918' }, owners: { samair: 'sam', studio: 'alex' }, requests: [], requesting: null }, channels: ['general'],
    messages: [], queued: [], unread: [], localKeys: {}, error: null, options: options, askingSuggested: ['kestrel/storefront'], boundaries: [{ name: 'Client', shared: true }]
  };
  function say() {
    view.active = [
      at('alex', feedOf(view.options), view.options), at('studio', { worktrees: [], todos: [] }, { files: true }),
      at('sam', { worktrees: [tree('x', 'storefront', 'charges', null, [session('x1', 'Handle duplicate payments', 'idle', 5), session('x2', 'Name the refund states', 'working', 1)])], todos: [] }, { todos: true })
    ];
    view.cached = [at('priya', { worktrees: [], todos: [] }, { activity: false })];
    return JSON.parse(JSON.stringify(view));
  }
  Object.assign(view, window.TEAM_VIEW);
  window.teamFixture = view;
  window.teamPublished = [];
  mockInvoke({
    team_counts: function () { return { Kestrel: 0 }; },
    team_lanes: function () { return { people: [], lanes: [], prs: {} }; },
    team_view: function (args) { return args.project === 'Kestrel' ? say() : null; },
    team_preview: function (args) { return { scope: 'scope-' + (window.teamNewRepo || ''), feed: feedOf(args.options, true) }; },
    team_change: function (args) {
      var c = args.change;
      if (c.kind === 'publish') { window.teamPublished.push(c); view.options = c.options; }
      if (c.kind === 'invite') return 'kestrel-4821-lantern-harbor';
      return null;
    }
  });
  if (!window.TEAM_TAB) return;
  waitFor(function () { return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; }); })
    .then(function (b) { b.click(); return waitFor(function () { return q('.ca-team [aria-label="Team settings"]'); }); })
    .then(function (b) { b.click(); return waitFor(function () { return q('#ca-team-options-' + window.TEAM_TAB + '-tab'); }); })
    .then(function (b) { b.click(); if (window.TEAM_THEN) return wait(300).then(window.TEAM_THEN); });
})();
