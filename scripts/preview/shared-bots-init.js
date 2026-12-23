// A team that shares bots (teamBots.ts), beside the bots `window.__BOTS__` makes up: Sam shares
// Release notes, which you have no copy of, and Security obligations is yours, shared or not as
// `window.__SHARED__` says before this file: `own` (yours alone, to share), `shared` (the default:
// your copy goes by what everyone's does) or `changed` (Sam changed its instructions since). What's
// done to them is kept, and what was asked of the engine is in `window.sharedAsked`. In #general,
// Sam asked Security obligations something and Sam's copy answered, adding to team memory.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/shared-bots-init.js PREVIEW_NAME=shared-bots scripts/preview.sh sessions
(function () {
  var state = window.__SHARED__ || 'shared';
  var now = Date.now();
  var day = 24 * 3600e3;
  var SEC = 'd5ec'.repeat(16);
  var REL = 'a1b2'.repeat(16);
  var ONE = 'You keep Northwind’s security obligations: triage new advisories and say what each one means for us. Never merge a fix yourself.';
  var TWO = 'You keep Northwind’s security obligations: triage new advisories and say what each one means for us. You may open a PR for a patch release. Never merge a fix yourself.';
  var who = { alex: { person: 'one', name: 'Alex', mine: true }, sam: { person: 'two', name: 'Sam', mine: false }, maya: { person: 'three', name: 'Maya', mine: false } };
  var known = function (id, text, by, from, ago, more) { return Object.assign({ id: id, text: text, from: from, byHand: !from, who: who[by], at: now - ago }, more || {}); };
  window.sharedAsked = [];
  localStorage.setItem('codealong.project', 'All projects');
  window.__BOTS__ = Object.assign({}, window.__BOTS__, state === 'own' ? {} : { shared: { shared: { room: 'room', id: SEC, version: 'v1' }, own: 'Keep answers to me short.', prompt: ONE } });

  var security = {
    id: SEC, project: 'Northwind', room: 'room', name: 'Security obligations', emoji: '🛡️', prompt: state === 'changed' ? TWO : ONE, version: state === 'changed' ? 'v2' : 'v1', copy: 'b-sec', yours: true,
    sharedBy: who.alex, sharedAt: now - 8 * day, changedBy: state === 'changed' ? who.sam : who.alex, changedAt: now - (state === 'changed' ? 2 * 3600e3 : 8 * day),
    people: [{ who: who.alex, since: now - 8 * day, current: state !== 'changed' }, { who: who.sam, since: now - 7 * day, current: true }, { who: who.maya, current: false }],
    memory: [
      known('m1', 'The docs repo’s advisories are all in build tools: none ships to anyone.', 'sam', '#general', 40 * 60e3, { thread: 'q'.repeat(20) }),
      known('m2', 'The signing key rotates every 90 days, next in February.', 'alex', '#general', 26 * 3600e3),
      known('m3', 'A fix that touches sign-in needs a second person’s review.', 'sam', '', 4 * day),
    ],
  };
  var notes = {
    id: REL, project: 'Northwind', room: 'room', name: 'Release notes', emoji: '📝', version: REL, yours: false, sharedBy: who.sam, sharedAt: now - 3 * day, changedBy: who.sam, changedAt: now - 3 * day,
    prompt: 'You write Northwind’s release notes. When a release is tagged, draft them from the changes merged since the last one, in plain words a customer would use, and open them as a PR.',
    people: [{ who: who.alex, current: false }, { who: who.sam, since: now - 3 * day, current: true }, { who: who.maya, since: now - 2 * day, current: true }],
    memory: [known('m4', 'Customers call the export page “downloads”.', 'maya', '#general', day)],
  };
  var bots = state === 'own' ? [notes] : [security, notes];

  // Sam changes the shared instructions.
  window.samChanges = function () { Object.assign(security, { prompt: TWO, version: 'v2', changedBy: who.sam, changedAt: Date.now() }); security.people[0].current = false; };

  var general = { kind: 'channel', name: 'general' };
  var member = function (id, name) { return { id: id, name: name, comment: true }; };
  var root = 'q'.repeat(64);
  var post = function (id, author, body, ago, extra) {
    return { id: id, author: author, at: now - ago, post: Object.assign({ topic: general, body: body, reply: null, mention: [], link: null, action: 'discuss', anchor: null }, extra || {}) };
  };
  var view = {
    includeComputers: true, automatic: {}, sponsors: [], me: 'one', host: 'one', room: 'room', waiting: false, online: true, pending: [],
    members: [member('one', 'Alex'), member('two', 'Sam'), member('three', 'Maya')], identity: { owners: {}, requests: [], requesting: null, verified: {} }, channels: ['general'],
    active: ['one', 'two', 'three'].map(function (id) { return { member: id, presence: { looking: null, typing: false }, feed: { worktrees: [], todos: [] } }; }),
    messages: [
      post(root, 'two', '@Security obligations do the docs advisories matter?', 45 * 60e3),
      post('answer', 'two', 'No: all four are in build tools, and none of them ships.', 41 * 60e3, { reply: root, mention: ['two'], anchor: 'codealong.bot/1/' + SEC.slice(0, 32) + '/Security obligations' }),
    ],
    queued: [], unread: [], options: { activity: true, titles: true, conversations: true, todos: false }, localKeys: {}, error: null,
  };
  var ops = {
    share: function (op) {
      security.prompt = op.prompt;
      bots.unshift(security);
      return { prompt: op.prompt, own: op.own, team: false, shared: { room: 'room', id: SEC, version: security.version } };
    },
    add: function (op) {
      notes.people[0] = { who: who.alex, since: Date.now(), current: true };
      return Object.assign({}, op.bot, { id: 'b-notes', shared: { room: 'room', id: REL, version: REL } });
    },
    settle: function (op) {
      return op.accept ? { prompt: TWO, shared: { room: 'room', id: SEC, version: 'v2' } } : { shared: { room: 'room', id: SEC, version: 'v1', passed: 'v2' } };
    },
    know: function (op) { security.memory.unshift(known('new', op.text, 'alex', '', 0)); return null; },
    forget: function (op) { security.memory = security.memory.filter(function (k) { return k.id !== op.entry; }); return null; },
    stop: function () { bots.shift(); return {}; },
  };
  mockInvoke({
    team_counts: function () { return { Northwind: 0 }; },
    team_view: function (args) { return args.project === 'Northwind' ? JSON.parse(JSON.stringify(view)) : null; },
    team_change: function (args) {
      window.sharedAsked.push(args.change);
      if (args.change.kind === 'post') view.messages.push(post('new-' + view.messages.length, 'one', args.change.post.body, 0, args.change.post));
      return null;
    },
    team_bots: function () { return JSON.parse(JSON.stringify({ teams: [{ project: 'Northwind', room: 'room', you: 'Alex' }], bots: bots })); },
    team_bot_op: function (args) { window.sharedAsked.push(args.op); return ops[args.op.op](args.op); },
  });
})();
