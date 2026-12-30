// Checks a schedule's mark on its row and in its panel (emblems.rs, schedules.ts `scheduleMark`,
// SchedulesView.tsx, SchedulePanel.tsx):
// - a schedule that starts sessions shows its own emblem (16px on its row, 20px in its panel),
//   and its run's sessions wear the same one;
// - one that wakes a bot shows the bot's face (or a robot icon when it has none), never a stale
//   schedule emblem;
// - one that sends to a session shows that session's emblem when it has one, else none;
// - one that runs a shell command shows a terminal icon, never a stale schedule emblem;
// - on one line, every row's name lines up whether it has an emblem, an icon mark, or neither.
// @fixture-run: PREVIEW_SCHEDULES=scripts/preview/schedules-sample.json scripts/preview.sh schedules '' scripts/preview/schedule-emblems-check.js
(function () {
  localStorage.setItem('codealong.scheduleRows', 'one');
  var OWL = { emoji: '🦉', name: 'owl' };
  var PARROT = { emoji: '🦜', name: 'parrot' };
  var SHIELD = { emoji: '🛡️', name: 'Security bot' };
  var STALE = { emoji: '🔥', name: 'stale' };
  var invoke = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = invoke(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      var base = (b.schedules || [])[0];
      var folder = base ? base.run.folder : '';
      var worktree = (b.lanes || []).filter(function (l) { return l.path === folder; })[0];
      var wtId = worktree ? worktree.id : undefined;
      var project = worktree ? worktree.project : undefined;
      b.bots = (b.bots || []).concat([
        { id: 'b-sec', slug: 'sec', name: 'Security bot', emoji: '🛡️', face: SHIELD, prompt: 'Watch alerts', folder: folder, worktree: wtId, project: project, account: '', freshAfter: '1d', may: { send: true, start: true, wake: false }, paused: false, n: 1, waiting: 0, triggers: ['s-bot-face'], past: [], runs: [], createdAt: Date.now() - 86400e3, updatedAt: Date.now() - 3600e3 },
        { id: 'b-plain', slug: 'plain', name: 'Plain bot', emoji: '', prompt: 'Watch deploys', folder: folder, worktree: wtId, project: project, account: '', freshAfter: '1d', may: { send: true, start: true, wake: false }, paused: false, n: 1, waiting: 0, triggers: ['s-bot-plain'], past: [], runs: [], createdAt: Date.now() - 86400e3, updatedAt: Date.now() - 3600e3 },
      ]);
      var theirs = {};
      var targetSessKey = null;
      (b.schedules || []).forEach(function (s) {
        if (s.run.to === 'new' || s.run.to === 'thread') {
          s.emblem = OWL;
          s.runs.forEach(function (r) { if (r.session) theirs[r.session] = true; });
        } else if (s.run.to === 'command') {
          // Even if a stale emblem arrived, command schedules render a terminal icon instead.
          s.emblem = STALE;
        } else if (s.run.to === 'session') {
          if (s.name === 'Release notes') {
            targetSessKey = s.run.session;
            // As the engine sends it (`apply_schedule_emblems`), the resolved target's emblem.
            s.emblem = PARROT;
          } else {
            delete s.emblem;
          }
        }
      });
      // Add two bot schedules (both carrying stale schedule emblems) and one session schedule
      // targeting a session with no emblem, so every mark variant is in the Repeating section.
      var mk = function (id, name, run, emblem) {
        return Object.assign({}, base, { id: id, name: name, when: { kind: 'time', rule: 'weekdays 10:00' }, whenWords: 'Weekdays at 10:00', nextAt: Date.now() + 7200e3, once: false, paused: false, finished: undefined, runs: [], asked: 0, run: run, emblem: emblem });
      };
      b.schedules = (b.schedules || []).concat([
        mk('s-bot-face', 'Bot with face', { to: 'bot', bot: 'b-sec', session: '', folder: folder, worktree: false, account: '', prompt: 'Check alerts', freshAfter: '' }, STALE),
        mk('s-bot-plain', 'Bot without face', { to: 'bot', bot: 'b-plain', session: '', folder: folder, worktree: false, account: '', prompt: 'Check deploys', freshAfter: '' }, STALE),
        mk('s-sess-bare', 'Bare session ping', { to: 'session', session: 'claude:claude:no-emblem', folder: folder, worktree: false, account: '', prompt: 'Ping', freshAfter: '' }, undefined),
      ]);
      b.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.key === targetSessKey) s.emblem = PARROT;
          else if (theirs[s.key]) s.emblem = OWL;
          else delete s.emblem;
        });
      });
      return b;
    });
  };

  var rowOf = function (name) {
    return all('.ca-schedrow').filter(function (r) { return r.querySelector('.ca-schedrow-name').textContent === name; })[0];
  };
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  };
  var run = async function () {
    await until(function () { return !!rowOf('Morning triage') && !!rowOf('Bot with face'); }, 20000, 'the schedules');
    await wait(300);

    var triage = rowOf('Morning triage');
    var emblem = triage.querySelector('.ca-lane-line1 > .ca-emblem');
    check('a schedule that starts sessions shows its emblem', !!emblem && emblem.textContent === '🦉' && emblem.title === 'owl', emblem && emblem.outerHTML);
    check('before its name', !!emblem && emblem.nextElementSibling.classList.contains('ca-schedrow-name'));
    check('the size a session’s row has', !!emblem && emblem.getBoundingClientRect().width === 16);

    var botFaceRow = rowOf('Bot with face');
    var botFaceEl = botFaceRow.querySelector('.ca-lane-line1 > .ca-emblem');
    check('one that wakes a bot shows its bot’s face, not a stale emblem', !!botFaceEl && botFaceEl.textContent === '🛡️' && botFaceEl.title === 'Security bot', botFaceEl ? botFaceEl.outerHTML : botFaceRow.innerHTML);

    var botPlainRow = rowOf('Bot without face');
    var botPlainMark = botPlainRow.querySelector('.ca-lane-line1 > .ca-schedmark');
    check('one that wakes a bot without a face shows a robot icon', !botPlainRow.querySelector('.ca-lane-line1 > .ca-emblem') && !!botPlainMark && botPlainMark.title === 'Wakes Plain bot', botPlainRow.innerHTML);

    var sendsRow = rowOf('Release notes');
    var sendsEmblem = sendsRow && sendsRow.querySelector('.ca-lane-line1 > .ca-emblem');
    check('one that sends to a session shows that session’s emblem', !!sendsEmblem && sendsEmblem.textContent === '🦜' && sendsEmblem.title === 'parrot', sendsEmblem ? sendsEmblem.outerHTML : 'none');

    var bareRow = rowOf('Bare session ping');
    check('one that sends to a session with no emblem shows none', !!bareRow && !bareRow.querySelector('.ca-lane-line1 > :is(.ca-emblem, .ca-schedmark)'), bareRow && bareRow.innerHTML);

    var cmdRow = rowOf('Prune old worktrees');
    var cmdMark = cmdRow && cmdRow.querySelector('.ca-lane-line1 > .ca-schedmark');
    check('one that runs a shell command shows a terminal icon, not a stale emblem', !!cmdRow && !cmdRow.querySelector('.ca-lane-line1 > .ca-emblem') && !!cmdMark && cmdMark.title === 'Runs a shell command', cmdRow && cmdRow.innerHTML);

    // Every name on one line starts at the same x, across emblem, icon mark, and bare rows.
    var lefts = [triage, botFaceRow, botPlainRow, sendsRow, bareRow, cmdRow].map(function (r) {
      return Math.round(r.querySelector('.ca-schedrow-name').getBoundingClientRect().left);
    });
    check('every row’s name lines up across emblems, icon marks, and bare rows', Math.max.apply(null, lefts) - Math.min.apply(null, lefts) <= 1, lefts.join(', '));

    press(triage);
    await until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Morning triage'; }, 5000, 'Morning triage panel');
    var big = q('.ca-schedinsp .ca-panelhead-mark .ca-emblem');
    var named = q('.ca-schedinsp .ca-schedinsp-name').getBoundingClientRect();
    check('its panel shows it larger, before its name', !!big && big.getBoundingClientRect().width === 20 && big.getBoundingClientRect().right <= named.left && big.textContent === '🦉', q('.ca-schedinsp-name').outerHTML);
    check('on the name’s line', !!big && Math.abs(big.getBoundingClientRect().top + 10 - (named.top + named.height / 2)) <= 2);
    var theirs = all('.ca-schedinsp .ca-psline .ca-emblem');
    check('a session in its panel shows the same one', theirs.length > 0 && theirs.every(function (e) { return e.textContent === '🦉'; }), theirs.length + ' of ' + all('.ca-schedinsp .ca-psline').length + ' sessions with one');

    press(botFaceRow);
    await until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Bot with face'; }, 5000, 'bot schedule panel');
    var botBig = q('.ca-schedinsp .ca-panelhead-mark .ca-emblem');
    check('bot schedule’s panel shows the bot’s face', !!botBig && botBig.textContent === '🛡️' && botBig.getBoundingClientRect().width === 20, botBig ? botBig.outerHTML : 'no emblem');

    press(botPlainRow);
    await until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Bot without face'; }, 5000, 'plain bot schedule panel');
    var plainIcon = q('.ca-schedinsp .ca-panelhead-mark svg');
    check('bot without face panel shows the robot icon', !q('.ca-schedinsp .ca-panelhead-mark .ca-emblem') && !!plainIcon && plainIcon.getAttribute('aria-label') === 'Wakes Plain bot', plainIcon ? plainIcon.outerHTML : 'no icon');

    press(sendsRow);
    await until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Release notes'; }, 5000, 'session schedule panel');
    var sendsBig = q('.ca-schedinsp .ca-panelhead-mark .ca-emblem');
    check('session schedule’s panel shows the target session’s emblem', !!sendsBig && sendsBig.textContent === '🦜' && sendsBig.getBoundingClientRect().width === 20, sendsBig ? sendsBig.outerHTML : 'no emblem');

    press(cmdRow);
    await until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Prune old worktrees'; }, 5000, 'command schedule panel');
    var cmdIcon = q('.ca-schedinsp .ca-panelhead-mark svg');
    check('command schedule’s panel shows the terminal icon', !q('.ca-schedinsp .ca-panelhead-mark .ca-emblem') && !!cmdIcon && cmdIcon.getAttribute('aria-label') === 'Runs a shell command', cmdIcon ? cmdIcon.outerHTML : 'no icon');

    done();
  };
  setTimeout(function () { run().catch(stopped); }, 1500);
})();
