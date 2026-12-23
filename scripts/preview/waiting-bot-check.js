// A bot resumes in a new session when you answer one of its asks. The old session leaves the
// board before the new one arrives, while another session waits behind the bot.
// @fixture-run: scripts/preview.sh waiting '' scripts/preview/waiting-bot-check.js
(async function () {
  window.__BOTS__ = { asking: true };
  var original = 'claude:claude:api-openapi';
  window.__WAITING_ASKED__ = { key: original };
  var showing = function () { return q('[data-shows-session]')?.dataset.showsSession; };
  var ask = function () { return q('.ca-botask-tray .ca-botask-title')?.textContent; };
  await waitFor(function () { return showing() === original && ask() === 'Image library advisory'; });
  var board = await window.__TAURI_INTERNALS__.invoke('get_board');
  var bot = board.bots.find(function (b) { return b.id === 'b-sec'; });
  var lane = board.lanes.find(function (l) { return l.sessions.some(function (s) { return s.key === original && !s.visitor; }); });
  var first = lane.sessions.find(function (s) { return s.key === original; });
  var push = function () { window.__emit('board', structuredClone(board)); };
  q('.ca-botask-tray .ca-question-choice').click();
  var answer = await waitFor(function () { return all('.ca-botask-tray .ca-composer-foot button').find(function (b) { return /Answer/.test(b.textContent) && !b.disabled; }); });
  answer.click();
  await waitFor(function () { return ask() === 'Sweep decisions'; });
  check('answered the first ask alone', sent('bot_op').length === 1 && last('bot_op').op.ask_id === 'ask-pin-v4');
  var box = function () { return q('.ca-composer-field textarea'); };
  type(box(), 'Check the release notes too.');
  bot.asks.shift();
  bot.session = undefined;
  board.lanes.forEach(function (l) { l.sessions = l.sessions.filter(function (s) { return s.key !== original; }); });
  push();
  await waitFor(function () { return q('.ca-waiting[inert]') || showing() !== original; });
  check('keeps the next ask visible without acting on the old session', q('.ca-waiting[inert]') && ask() === 'Sweep decisions', showing());
  var replacement = Object.assign({}, first, { key: 'claude:claude:resumed', status: 'working', asks: false });
  mockInvoke({ session_page: function (a, next) { return a.key === replacement.key ? botRecord(Date.now()) : next(); } });
  lane.sessions.push(replacement);
  bot.session = replacement.key;
  push();
  await waitFor(function () { return showing() === replacement.key; }, 5000, 'the bot’s resumed session');
  check('the next ask stays open on its working session', !q('.ca-waiting[inert]') && ask() === 'Sweep decisions' && !q('.ca-botask-qrow'), ask());
  await waitFor(function () { return box()?.value === 'Check the release notes too.'; }, 5000, 'the unsent draft on the new session');
  check('moves the draft without sending it', sent('send_to_session').length === 0);
  bot.asks = [];
  lane.sessions.pop();
  bot.session = undefined;
  push();
  await waitFor(function () { return showing() && showing() !== replacement.key; }, 5000, 'the next session after the last ask goes');
  check('the window moves on once the session and asks are gone', !q('.ca-botask-tray'), showing());
  done();
})().catch(stopped);
