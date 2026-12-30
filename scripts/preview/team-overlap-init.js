// Sam, on Northwind's team, is on the same work as one of your sessions: Jev says so of what you
// type in the quick panel, and Security obligations says so in its conversation, naming Sam's
// session by the id an agent has for it. Your sharing lists what your bots start by title once
// it's asked to. Used only in the headless preview (team-overlap-check.js).
(function () {
  window.__BOTS__ = {};
  var now = Date.now();
  var topic = { kind: 'session', owner: 'sam', id: 's' };
  var room = {
    includeComputers: true, automatic: {}, sponsors: [], me: 'me', host: 'me', room: 'northwind', waiting: false, online: true, pending: [],
    members: [{ id: 'me', name: 'Alex', comment: true }, { id: 'sam', name: 'Sam Reyes', comment: true }],
    identity: { owners: {}, requests: [], requesting: null, verified: {} }, channels: ['general'],
    active: [{ member: 'sam', presence: { looking: null, typing: false }, feed: { todos: [], worktrees: [
      { id: 'w', repo: 'northwind/app', branch: 'charge-backoff', pr: null, sessions: [{ id: 's', title: 'Back off between failed charges', status: 'working', at: now - 120000, conversation: true }] }
    ] } }],
    messages: [], queued: [], unread: [], options: { activity: true, titles: true, conversations: true, helpers: true, todos: false, agentLinks: false }, localKeys: {}, error: null
  };
  window.teamOverlap = { key: 'team:northwind:sam:s', told: 'teammate:0123456789abcdef', topic: topic };
  var lane;
  mockInvoke({
    get_board: function (args, next) {
      return next().then(function (board) {
        if (!lane) {
          lane = window.teammateLane(window.plainLane(board), { project: 'Northwind', room: 'northwind', owner: 'sam', person: 'sam', name: 'Sam Reyes', repo: 'northwind/app', branch: 'charge-backoff', sessions: [['s', 'Back off between failed charges', 'working', 2]] });
          // What the bot says goes after everything it has said, before what you last asked it.
          var said = window.__BOT_SAID__;
          if (said && window.__BOT_KEY__) {
            said.splice(said.length - 1, 0, {
              kind: 'post', at: now - 5 * 60e3, session: window.__BOT_KEY__, n: 14,
              text: '**Sam may be on the same work as you.** “Back off between failed charges” is under way on `charge-backoff`, and your billing session has just started on retries for the same charges. I’d ask Sam before yours goes further.',
              about: ['claude:claude2:billing-retries', window.teamOverlap.told]
            });
          }
        }
        board.decisions = Object.assign({}, board.decisions, { quick_panel: true });
        return board;
      });
    },
    route_quick: function (args) {
      var text = (args || {}).text || '';
      return {
        action: 'start', actions: [['start', 0.86], ['send', 0.1]], sessions: [], noSession: 0.9,
        lanes: [{ id: '/Users/me/projects/northwind-app', p: 0.9 }], repos: [{ id: 'Northwind/northwind-app', p: 0.9 }],
        ownWorktree: 0, ownWorktreeAsked: 0, habit: { new: 0, of: 0 }, duplicate: null,
        teammate: /charge/.test(text) ? { key: window.teamOverlap.key, project: 'Northwind', person: 'Sam Reyes', title: 'Back off between failed charges', repo: 'northwind/app', branch: 'charge-backoff', lastActivity: now - 120000, p: 0.82 } : null,
        model: 'jev-1.14.0', ms: 200, inputTokens: 9000
      };
    },
    search_text: function () { return { hits: [], building: false, off: false }; },
    team_counts: function () { return { Northwind: 0 }; },
    team_lanes: function (args) {
      var here = !(args || {}).project || args.project === 'Northwind';
      return { people: here ? [{ person: 'sam', name: 'Sam Reyes' }] : [], lanes: here && lane ? [lane] : [], prs: {} };
    },
    team_named: function (args) { return args.id === window.teamOverlap.told ? { key: window.teamOverlap.key, project: 'Northwind', name: 'Sam Reyes', title: 'Back off between failed charges' } : null; },
    team_view: function (args) { return wait(400).then(function () { return args.project === 'Northwind' ? JSON.parse(JSON.stringify(room)) : null; }); },
    team_change: function (args) {
      (window.teamChanges = window.teamChanges || []).push(args.change);
      if (args.change.kind === 'publish') room.options = args.change.options;
      return null;
    },
    team_preview: function (args) {
      var sessions = [{ id: 'mine', title: 'Fix the invoice totals', status: 'working', at: now, conversation: !!args.options.conversations }];
      if (args.options.bots === 'titles') sessions.push({ id: 'helper', title: 'Rotate the staging API keys', status: 'idle', at: now, conversation: false });
      return { scope: 'scope', feed: { todos: [], worktrees: [{ id: 'l', repo: 'northwind/app', branch: 'billing', pr: null, sessions: sessions }] } };
    }
  });
})();
