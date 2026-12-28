// A bot still at work has two asks open. A single Queue row opens both, stays selected
// through the first answer, then leaves when the last ask is dismissed.
// @fixture-run: scripts/preview.sh queue '' scripts/preview/queue-bot-check.js
(async function () {
  window.__BOTS__ = { asking: true, atWork: true };
  localStorage.setItem('codealong.project', 'All projects');
  var key = 'claude:claude:api-openapi';
  var row = function () { return document.getElementById('ca-queue-' + key); };
  var title = function () { return q('.ca-botask-tray .ca-botask-title')?.textContent; };
  var button = function (label) { return all('.ca-botask-tray .ca-composer-foot button:enabled').find(function (b) { return b.textContent.includes(label); }); };
  await waitFor(row, 10000, 'the working bot in Queue');
  check('the bot waits under Needs you with the count and first topic', /Needs you/.test(q('.ca-bay-toggle', row().closest('section')).textContent) && /3 questions · Image library advisory/.test(row().textContent), row().textContent);
  row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
  await waitFor(function () { return title() === 'Image library advisory'; });
  var board = await window.__TAURI_INTERNALS__.invoke('get_board');
  var bot = board.bots.find(function (b) { return b.session === key; });
  var s = board.lanes.flatMap(function (l) { return l.sessions; }).find(function (s) { return s.key === key && !s.visitor; });
  var push = function () { window.__emit('board', structuredClone(board)); };
  check('its turn is still running and the next ask is in the tray', s.status === 'working' && !s.asks && !!q('.ca-botask-qrow'));
  q('.ca-botask-tray .ca-question-choice').click();
  (await waitFor(function () { return button('Answer'); })).click();
  await waitFor(function () { return title() === 'Sweep decisions'; });
  check('only the first ask was answered', last('bot_op').op.ask_id === bot.asks[0].id);
  bot.asks.shift();
  push();
  await waitFor(function () { return /2 questions · Sweep decisions/.test(row()?.textContent); });
  check('the row stays selected for the remaining questions', row().classList.contains('is-selected') && title() === 'Sweep decisions');
  button('Dismiss').click();
  await waitFor(function () { return last('bot_op').op.op === 'dismiss-ask'; });
  bot.asks = [];
  delete s.bot.askedAt;
  push();
  await waitFor(function () { return !row(); });
  check('the last dismissal clears the tray and the queue row', !q('.ca-botask-tray') && !row());
  done();
})().catch(stopped);
