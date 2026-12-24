// A bot on another of your Macs in the windows that show a session as a card (SessionCard.tsx): its
// face, its status under its name and what it asks you over the box, as its panel has them in the
// main window, its answer going to it by its id there. In the waiting window, once its Mac says it
// went on in a new session, the card follows with the next question.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/linked-bot-cards-check.js
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh peek '' scripts/preview/linked-bot-cards-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_SIZE=1512,980 PREVIEW_WAIT=60000 scripts/preview.sh notch '' scripts/preview/linked-bot-cards-check.js
(async function () {
  var view, lane, session, bot;
  var question = function (text, options) { return { question: text, header: 'Release', multiSelect: false, options: options.map(function (label) { return { label: label, description: '' }; }) }; };
  var made;
  // One view of the linked Macs, kept and changed as they'd say it.
  var linked = function (next) {
    made = made || next().then(function (v) {
      view = v;
      lane = v.lanes.find(function (l) { return l.device.online && l.sessions.length; });
      session = lane.sessions[0];
      var mac = v.devices.find(function (d) { return d.short === lane.device.short; });
      mac.delegation = mac.remoteControl = true;
      var id = '@' + mac.short + ':b-watch';
      Object.assign(session, { title: 'Patrol', status: 'unread', asks: false, archived: false, visitor: false, snoozedUntil: undefined, emblem: { emoji: '🔎', name: 'Patrol' }, bot: { id: id, slug: 'patrol', name: 'Patrol', n: 3, current: true } });
      bot = { id: id, slug: 'patrol', name: 'Patrol', emoji: '🔎', prompt: '', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false },
        createdAt: 0, updatedAt: 0, n: 3, waiting: 0, triggers: [], past: [], runs: [], notes: '', session: session.key, kept: session.key, project: lane.project, worktree: lane.id,
        status: { line: '2 to patch · next look 9:00', at: Date.now() - 60000, session: session.key },
        asks: [
          { id: 'ask-1', at: Date.now() - 120000, title: 'Which patch first', text: 'Two patches are ready.', questions: [question('Which goes first?', ['The parser', 'The client'])] },
          { id: 'ask-2', at: Date.now() - 60000, title: 'Release day', text: 'Both fit this week.', questions: [question('Which day?', ['Monday', 'Tuesday'])] },
        ] };
      v.bots = [bot];
      return v;
    });
    return made.then(function (v) { return structuredClone(v); });
  };
  mockInvoke({
    devices: function (_, next) { return linked(next); },
    waiting_asked: function () { return window.__TAURI_INTERNALS__.invoke('devices').then(function (v) { return { key: v.bots[0].session }; }); },
    bot_op: function () { return null; },
  });
  var ask = function () { return q('.ca-botask-tray .ca-botask-title')?.textContent; };
  try {
    var v = await window.__TAURI_INTERNALS__.invoke('devices');
    var inNotch = !!(await until(function () { return q('.ca-notch') || q('.ca-peek-root, .ca-waiting'); }, 15000, 'its window')).closest('.ca-notch');
    if (inNotch) {
      var feed = await window.__TAURI_INTERNALS__.invoke('bar_feed');
      var item = { key: session.key, group: 'unread', status: 'unread', waiting: false, asks: false, title: session.title, account: session.account, laneId: lane.id, callsign: lane.callsign, project: lane.project, hidden: false, detail: null, since: 1000, openTarget: '', target: null, snoozedUntil: null, device: lane.device };
      window.__emit('bar-feed', Object.assign({}, feed, { loading: false, items: [item], recent: [], snoozed: [], reviews: [], due: [], todos: [], devices: [lane.device.short] }));
      q('.ca-notch-shape').dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
      // Once the pills show: before that a click on one is the closed notch's too, which puts its card away again.
      (await until(function () { return q('.ca-notch.is-pills .ca-notch-body .ca-hud-pill[data-key="' + session.key + '"]'); }, 5000, 'its pill')).click();
    } else if (q('.ca-peek-root')) {
      var there = v.lanes.find(function (l) { return l.id === lane.id; });
      var board = await window.__TAURI_INTERNALS__.invoke('get_board');
      window.__emit('peek-open', { id: 99, lane: there, session: there.sessions[0], terminal: board.apps.terminal, apps: board.apps, theme: board.theme, zoom: 100, room: 608, below: true, focus: false });
    }
    // The peek's card says them in its header, the other two in the head over it (PanelHead.tsx).
    var top = q('.ca-peek-root') ? { face: '.ca-sessinsp-top', name: '.ca-sessinsp-who', under: '.ca-sessinsp-who' } : { face: '.ca-panelhead-mark', name: '.ca-panelhead-name', under: '.ca-panelhead-under' };
    var status = await until(function () { return q(top.under + ' > .ca-botconv-status'); }, 15000, 'its status');
    check('its status is under its name', /2 to patch/.test(status.textContent) && q(top.name + ' > .ca-sessinsp-title').textContent === 'Patrol', status.textContent);
    check('its face opens nothing here, its settings being the main window’s', q(top.face + ' > .ca-botmark')?.tagName === 'SPAN');
    check('and what it asks is over the box, the oldest first', ask() === 'Which patch first', ask());
    q('.ca-botask-tray .ca-question-choice').click();
    (await until(function () { return all('.ca-botask-tray .ca-composer-foot button').find(function (b) { return /Answer/.test(b.textContent) && !b.disabled; }); }, 3000, 'Answer')).click();
    await until(function () { return ask() === 'Release day'; }, 5000, 'the next question');
    var op = last('bot_op').op;
    check('its answer goes to it by its id on its Mac', op.op === 'answer' && op.id === bot.id && op.ask_id === 'ask-1', JSON.stringify(op));
    if (q('.ca-waiting')) {
      // Its Mac goes on with it in a new session, after a push that has neither.
      var next = Object.assign({}, session, { key: session.key + '-2', status: 'working', bot: Object.assign({}, session.bot, { n: 4 }) });
      bot.asks.shift();
      bot.kept = next.key;
      bot.session = undefined;
      lane.sessions.shift();
      window.__emit('devices', structuredClone(view));
      await until(function () { return q('.ca-composer-footrow[inert]') || q('[data-shows-session]')?.dataset.showsSession !== session.key; }, 5000, 'the push without its session');
      check('between its sessions the card stays, with the question', ask() === 'Release day' && !!q('.ca-composer-footrow[inert]'), ask());
      lane.sessions.unshift(next);
      bot.session = next.key;
      window.__emit('devices', structuredClone(view));
      await until(function () { return q('[data-shows-session]')?.dataset.showsSession === next.key; }, 5000, 'its new session');
      check('and it follows to the new one, the question still open', ask() === 'Release day' && !q('.ca-composer-footrow[inert]'), ask());
    }
    done();
  } catch (e) { stopped(e); }
})();
