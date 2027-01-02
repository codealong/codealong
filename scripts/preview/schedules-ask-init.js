// Puts schedules on the board whose shell commands wait for you to allow them, or that you didn't
// allow (the engine's schedules/asks.rs): one that runs a command, one with a watch and a check,
// and two of the bot Security obligations', each ask on its session's card. `window.__ASK__`, set
// by a line before this file, picks what shows: `one` (the default), `two`, `bot` or `shared` (the
// first, run on each of your machines), the card of the session that asked; `waits`, `denied` or
// `bot-waits`, a schedule's row and panel; or `bot-wakes`, the bot's settings with what wakes it.
//   printf "window.__ASK__='two';\n" | cat - scripts/preview/schedules-ask-init.js > /tmp/init.js
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=/tmp/init.js PREVIEW_NAME=schedule-ask-two scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=/tmp/init.js PREVIEW_NAME=schedule-ask-waits scripts/preview.sh schedules
(function () {
  var shows = window.__ASK__ || 'one';
  var now = Date.now();
  var min = 60e3;
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.scheduleRows', 'two');
  if (shows.indexOf('bot') === 0) window.__BOTS__ = {};
  var wakes = 'Wakes the bot “Security obligations”';
  var made = {
    's-ask-one': {
      name: 'Prune merged branches', whenWords: 'Every day at 9:10', when: { kind: 'time', rule: 'daily 9:10' }, run: { to: 'command', command: 'git fetch --prune && python3 scripts/prune-branches.py --merged --older-than 14d' },
      asks: { when: 'Every day at 9:10', cwd: '', commands: [{ says: 'Run', command: 'git fetch --prune && python3 scripts/prune-branches.py --merged --older-than 14d' }] },
    },
    's-ask-two': {
      name: 'Once the release build is green', once: true, whenWords: 'When `gh run list --workflow release.yml …` prints new lines, every 5m', when: { kind: 'watch', command: "gh run list --workflow release.yml --json databaseId --jq '.[].databaseId'", every: '5m', mode: 'lines' },
      onlyIf: 'test -f dist/manifest.json && echo ready', run: { to: 'session', prompt: 'The release build is out: read its log and post the changelog.' },
      asks: { when: 'Looks every 5m for something new, until its first run', does: 'Sends to this session', cwd: '', commands: [{ says: 'Watch', command: "gh run list --workflow release.yml --json databaseId --jq '.[].databaseId'" }, { says: 'Check before each run', command: 'test -f dist/manifest.json && echo ready' }] },
    },
    's-ask-bot': {
      name: 'Once the staging keys are rotated', once: true, bot: true, whenWords: 'Every 5 minutes, only if `gh api …/secrets …` prints something', when: { kind: 'time', rule: 'every 5m' },
      onlyIf: "gh api repos/northwind/api/actions/secrets --jq '.secrets[] | select(.updated_at > \"2027-01-01\") | .name'", run: { to: 'bot', bot: 'b-sec', prompt: 'The keys are rotated: check the services read them, then close the obligation.' },
      asks: { when: 'Every 5 minutes, until its first run', does: wakes, cwd: '', commands: [{ says: 'Check before each run', command: "gh api repos/northwind/api/actions/secrets --jq '.secrets[] | select(.updated_at > \"2027-01-01\") | .name'" }] },
    },
  };
  if (shows === 'shared') made['s-ask-one'].asks.machines = 'on each of your machines';
  var pendingOf = function (id) {
    var s = made[id];
    var asks = Object.assign({ id: id, name: s.name }, s.asks);
    var input = asks.commands.length === 1 && asks.commands[0].says === 'Run' ? asks.commands[0].command : asks.commands.map(function (c) { return c.says + ':\n' + c.command; }).join('\n\n');
    return { id: 'schedule-ask-' + id, label: 'Run on a schedule · `' + asks.commands[0].command + '`', input: input, cannot: null, schedule: asks };
  };
  // The session each one's ask is on, once the board is there.
  var on = {};
  var answered = {};
  mockInvoke({
    get_board: async function (_, next) {
      var board = await next();
      var all = board.lanes.filter(function (l) { return !l.hidden && !l.device; }).flatMap(function (l) { return l.sessions.filter(function (s) { return !s.visitor && !s.archived && !s.bot && s.harness === 'claude'; }).map(function (s) { return { lane: l, session: s }; }); });
      var named = function (key) { return all.filter(function (x) { return x.session.key === key; })[0]; };
      var bot = board.lanes.flatMap(function (l) { return l.sessions.map(function (s) { return { lane: l, session: s }; }); }).filter(function (x) { return x.session.bot && x.session.bot.id === 'b-sec'; })[0];
      var host = { 's-ask-one': named('claude:claude2:invoice-totals'), 's-ask-two': named('claude:claude2:search-ranking'), 's-ask-bot': bot };
      Object.keys(made).forEach(function (id) {
        var s = made[id];
        if (!host[id]) return;
        var key = host[id].session.key;
        on[id] = key;
        s.asks.cwd = host[id].lane.path.replace(/^\/Users\/[^/]+/, '~');
        if (s.run.to === 'session') s.asks.does = 'Sends to “' + host[id].session.title + '”';
        var deniedAt = answered[id] === false || (shows === 'denied' && id === 's-ask-one') ? now - 2 * min : undefined;
        var waits = answered[id] === undefined && !deniedAt;
        board.schedules = (board.schedules || []).concat([Object.assign({
          id: id, paused: false, onlyIf: '', quiet: false, overlap: 'skip', catchUp: 'once', perDay: null, notes: false, createdAt: now - 4 * min, updatedAt: now - 4 * min, createdBy: key, asked: 0, runs: [],
        }, { name: s.name, when: s.when, whenWords: s.whenWords, once: s.once, onlyIf: s.onlyIf || '' }, {
          run: Object.assign({ to: 'new', session: s.run.to === 'session' ? key : '', folder: host[id].lane.path, worktree: false, account: '', model: null, effort: null, place: null, prompt: '', freshAfter: '' }, s.run),
          nextAt: answered[id] ? now + 30 * min : undefined,
        }, waits || deniedAt ? { commandAsk: { id: 'schedule-ask-' + id, session: key, at: now - 4 * min, deniedAt: deniedAt }, asks: pendingOf(id).schedule, asksOn: waits ? key : undefined } : {})]);
        if (waits) Object.assign(host[id].session, { status: 'needs', need: 'approval', asks: false, live: true, stoppable: false, steerable: false, running: null, statusSince: now - 4 * min, excerpt: pendingOf(id).label }, id === 's-ask-bot' ? {} : { detail: pendingOf(id).label });
      });
      if (bot) (board.bots || []).forEach(function (b) { if (b.id === 'b-sec') b.triggers = (b.triggers || []).concat(['s-ask-bot']); });
      return board;
    },
    session_pending: async function (args, next) {
      var id = Object.keys(on).filter(function (k) { return on[k] === args.key && answered[k] === undefined; })[0];
      return id ? pendingOf(id) : next();
    },
  });
  window.__ASKS__ = { on: on, pendingOf: pendingOf, answer: function (id, allow) { answered[id] = allow; } };
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var of = { one: 's-ask-one', shared: 's-ask-one', two: 's-ask-two', bot: 's-ask-bot', waits: 's-ask-two', denied: 's-ask-one', 'bot-waits': 's-ask-bot', 'bot-wakes': 's-ask-bot' }[shows];
  if (!of) return;
  var steps = 0;
  var tick = setInterval(function () {
    if (steps++ > 80) return clearInterval(tick);
    if (shows === 'waits' || shows === 'denied' || shows === 'bot-waits') {
      if ((document.querySelector('.ca-schedinsp-name') || {}).textContent === made[of].name) return clearInterval(tick);
      var row = Array.prototype.filter.call(document.querySelectorAll('.ca-schedrow'), function (r) { return r.querySelector('.ca-schedrow-name').textContent === made[of].name; })[0];
      if (row) press(row);
      return;
    }
    if (shows === 'bot-wakes' && document.querySelector('.ca-botdlg')) return clearInterval(tick);
    if (shows !== 'bot-wakes' && document.querySelector('.ca-schedask-line')) return clearInterval(tick);
    if (shows === 'bot-wakes') {
      var face = Array.prototype.filter.call(document.querySelectorAll('.ca-panelhead .ca-botmark'), function (e) { return /bot:security/.test(e.title); })[0];
      if (face) return face.click();
    }
    var hit = on[of] && document.querySelector('[id$="::' + on[of] + '"]');
    if (hit) press(hit);
  }, 120);
})();
