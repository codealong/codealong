// Checks consistent queue auto-advance across questions, bot asks, approvals, and the final item
// (`QueueEnd`) in Queue / Waiting (`WaitingWork.tsx`, `SessionApproval.tsx`, `BotAsk.tsx`,
// `SessionPanel.tsx`), plus ⌘-click on Send to advance:
// 1. Plain-clicking Answer on a session's AskUserQuestion advances to the next waiting item.
// 2. Plain-clicking Answer on the first of two bot asks keeps the bot open for the second ask;
//    plain-clicking Answer on the final bot ask advances to the next waiting item.
// 3. Plain-clicking Allow on the last waiting item transitions to QueueEnd ("Nothing else waits").
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-advance-check.js
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/queue-advance-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var now = Date.now();
  var qPending = {
    id: 'ask-q1',
    label: 'Asks you · Ship the queue change?',
    input: null,
    cannot: null,
    questions: [{ question: 'Ship the queue change?', header: 'Ship', options: [{ label: 'Ship it' }, { label: 'Hold' }] }],
  };
  var callPending = {
    id: 'call-c1',
    label: 'Bash · `npm test`',
    input: 'npm test',
    cannot: null,
    always: true,
  };
  var botAsks = [
    {
      id: 'ask-b1',
      at: now - 2 * 3600e3,
      title: 'Rotate staging key?',
      questions: [{ question: 'Rotate staging key now?', header: 'Key', options: [{ label: 'Rotate' }, { label: 'Later' }] }],
    },
    {
      id: 'ask-b2',
      at: now - 2 * 3600e3 + 5000,
      title: 'Prune old previews?',
      questions: [{ question: 'Prune old previews?', header: 'Previews', options: [{ label: 'Prune' }, { label: 'Keep' }] }],
    },
  ];
  var picked = [];
  var botId = 'b-queue-adv';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_pending' && picked.length >= 3) {
      if ((args || {}).key === picked[0]) {
        window.__calls.push([cmd, args, options]);
        return Promise.resolve(qPending);
      }
      if ((args || {}).key === picked[2]) {
        window.__calls.push([cmd, args, options]);
        return Promise.resolve(callPending);
      }
    }
    if (cmd === 'session_answer') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(args && args.answers ? 'Answered.' : 'Allowed.');
    }
    if (cmd === 'bot_op') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve({});
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.todoQueue = { due: [], ready: [] };
      (board.prs || []).forEach(function (pr) {
        pr.reviewRequested = false;
        pr.waitsToMerge = false;
        pr.teamAsks = [];
      });
      var seen = {};
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          s.paged = undefined;
          s.urgent = undefined;
          s.loud = undefined;
          s.suggestions = undefined;
          if (l.hidden || l.device || s.visitor || s.archived || seen[s.key] || picked.length >= 3) return;
          seen[s.key] = true;
          var idx = picked.length;
          picked.push(s.key);
          s.status = 'needs';
          s.statusSince = now - (3 - idx) * 3600e3;
          s.lastActivity = s.statusSince;
          s.stalledSince = null;
          s.live = true;
          s.hosted = false;
          s.stoppable = false;
          s.helper = undefined;
          if (idx === 0) {
            s.title = 'Question A';
            s.asks = false;
            s.need = 'question';
            s.excerpt = qPending.label;
          } else if (idx === 1) {
            s.title = 'Bot B';
            s.asks = true;
            s.need = undefined;
            s.excerpt = 'Asks you (2 asks) · Rotate staging key?';
            s.bot = { id: botId, slug: 'queue-bot', name: 'Bot B', n: 1, current: true, paused: false };
          } else {
            s.title = 'Approval C';
            s.asks = false;
            s.need = 'approval';
            s.excerpt = callPending.label;
          }
        });
      });
      board.bots = [
        {
          id: botId,
          slug: 'queue-bot',
          name: 'Bot B',
          n: 1,
          session: picked[1],
          said: now - 3600e3,
          paused: false,
          starting: false,
          past: [],
          runs: [],
          triggers: [],
          dashboards: [],
          attached: [],
          asks: botAsks,
          bot: { id: botId, slug: 'queue-bot', name: 'Bot B', account: '', folder: '/r/app', prompt: 'Watch.', may: { send: true, start: true, wake: false } },
        },
      ];
      return board;
    });
  };

  var title = function () { var t = q('.ca-waiting .ca-panelhead-name, .ca-waiting .ca-sessinsp-title'); return t ? t.textContent.trim() : ''; };
  var strip = function () { var n = q('.ca-waiting .ca-reply-queue-note'); return n ? n.textContent : ''; };
  var end = function () { var e = q('.ca-waiting-empty'); return e ? e.textContent : ''; };
  var btn = function (root, text) {
    return all('button', root).filter(function (b) { return b.textContent.trim().indexOf(text) === 0; })[0];
  };

  say('queue advance check: waiting for Question A');
  until(function () { return picked.length === 3 && title().indexOf('Question A') >= 0 && !!q('.ca-waiting .ca-composer.is-questions'); }, 20000, 'Question A with its question card')
    .then(function () {
      var card = q('.ca-waiting .ca-composer.is-questions');
      btn(card, 'Ship it').click();
      return wait(50);
    })
    .then(function () {
      var card = q('.ca-waiting .ca-composer.is-questions');
      btn(card, 'Answer').click();
      return until(function () { return title().indexOf('Bot B') >= 0 && !!q('.ca-waiting .ca-botask-tray'); }, 5000, 'advance to Bot B');
    })
    .then(function () {
      check('plain Answer on a question advances to the next queue item', title().indexOf('Bot B') >= 0, title());
      check('strip says how Question A went', /Question A: Answered\./.test(strip()), strip());
      var tray = q('.ca-waiting .ca-botask-tray');
      check('Bot B opens on its first open ask', /Rotate staging key\?/.test((q('.ca-botask-title', tray) || {}).textContent || ''), tray.textContent.slice(0, 120));
      q('.ca-question-choice', tray).click();
      return wait(50);
    })
    .then(function () {
      var tray = q('.ca-waiting .ca-botask-tray');
      btn(tray, 'Answer').click();
      return until(function () { return /Prune old previews\?/.test((q('.ca-waiting .ca-botask-tray .ca-botask-title') || {}).textContent || ''); }, 5000, 'second bot ask');
    })
    .then(function () {
      check('answering the first of two bot asks stays on the bot and opens the second ask', title().indexOf('Bot B') >= 0, title());
      var tray = q('.ca-waiting .ca-botask-tray');
      q('.ca-question-choice', tray).click();
      return wait(50);
    })
    .then(function () {
      var tray = q('.ca-waiting .ca-botask-tray');
      btn(tray, 'Answer').click();
      return until(function () { return title().indexOf('Approval C') >= 0 && !!q('.ca-waiting .ca-composer.is-approval'); }, 5000, 'advance to Approval C');
    })
    .then(function () {
      check('answering the final bot ask advances to the next queue item', title().indexOf('Approval C') >= 0, title());
      check('strip says how Bot B went', /Bot B: answered\./.test(strip()), strip());
      var card = q('.ca-waiting .ca-composer.is-approval');
      btn(card, 'Allow').click();
      return until(function () { return /Nothing else waits on you/.test(end()); }, 5000, 'QueueEnd after final item');
    })
    .then(function () {
      check('plain Allow on the last waiting item transitions to QueueEnd', /Nothing else waits on you/.test(end()), end());
      check('QueueEnd says how the last item went', /Approval C: Allowed\./.test(end()), end());
    })
    .then(done, stopped);
})();
