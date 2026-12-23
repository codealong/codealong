// Dashboards shared with Northwind's team (engine sharing/network/dashboards.rs), over the sample
// ones (PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json): yours, which the team's Sam and
// Kim don't have until you share them, and Sam's Release train, a copy to read. What a window asks
// of the team is in window.teamAsked.
(function () {
  localStorage.setItem('codealong.view', 'dashboards');
  window.teamAsked = [];
  var min = function (n) { return Date.now() - n * 60e3; };
  var by = { kind: 'teammate', name: 'Sam' };
  var section = function (id, title, width, content, at) {
    return { id: id, title: title, width: width, content: content, written: { by: by, at: min(at), rev: 1 }, history: [], trends: {} };
  };
  var item = function (id, title, sub, more) { return Object.assign({ id: id, title: title, sub: sub, tags: [], links: [], flag: false, log: [] }, more); };
  var sams = {
    id: '@team:room:sam:0123456789abcdef0123456789abcdef', name: 'Release train · Sam', project: 'Northwind', pinned: false, createdAt: min(9000), updatedAt: min(12),
    team: { kind: 'theirs', by: 'Sam' },
    sections: [
      section('headline', 'Headline', 'full', { kind: 'stats', stats: [
        { id: 'next', label: 'Next release', value: '2.14', detail: 'Thursday, if checkout lands', trend: [] },
        { id: 'blockers', label: 'Blockers', value: '1', tone: 'bad', detail: 'Checkout retry', trend: [] },
        { id: 'crash-free', label: 'Crash-free sessions', value: '99.8%', tone: 'good', detail: 'Last 7 days', trend: [99.1, 99.3, 99.2, 99.6, 99.7, 99.8] },
      ] }, 12),
      section('open', 'Still to land', 'half', { kind: 'items', groupBy: 'status', items: [
        item('retry', 'Checkout retries forget the cart', 'Blocks the release', { status: 'blocked', links: ['pr:northwind/northwind-app#405'] }),
        item('copy', 'Settings copy pass', 'Kim has the words', { status: 'inProgress' }),
      ] }, 12),
      section('summary', 'Where it stands', 'half', { kind: 'note', text: 'One thing holds **2.14** back: a checkout retry drops what was in the cart. The fix is in review.' }, 40),
    ],
  };
  dashboardsRead().then(function (all) {
    all.forEach(function (d) { d.team = { kind: 'yours' }; });
    all.push(sams);
  });
  var find = function (id) { return window.__dashboards.filter(function (d) { return d.id === id; })[0]; };
  var why = { live: 'live', custom: 'custom' };
  mockInvoke({
    dashboard_sharing: function (args) {
      var d = find(args.id);
      return {
        project: d.project, room: 'room', people: ['Sam', 'Kim'], shared: d.team.kind === 'shared',
        goes: d.sections.filter(function (s) { return !why[s.content.kind]; }).map(function (s) { return s.title; }),
        stays: d.sections.filter(function (s) { return why[s.content.kind]; }).map(function (s) { return { title: s.title, why: why[s.content.kind], some: false }; }),
      };
    },
    team_change: function (args) {
      window.teamAsked.push(args);
      if (args.change.kind === 'dashboard') find(args.change.id).team = { kind: args.change.shared ? 'shared' : 'yours' };
      return null;
    },
  });
})();
