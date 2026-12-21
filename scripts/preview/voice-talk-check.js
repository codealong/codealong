// Checks a session that talks with you (listen.rs `Role::Talk`): its row shows its own status, with
// the chip that says the microphone's on, where a meeting's shows the recording light; and its
// strip says where it is with what you said (listening.ts `talkShows`): listening, working, with
// what you say meanwhile said to wait, your turn, asking you something, with the question to
// answer out loud, and waiting at a prompt, which is answered by hand.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/voice-talk-check.js
(function () {
  var key = 'claude:claude:api-openapi';
  window.__PREVIEW_VOICE__ = true;
  window.__BOTS__ = {};
  window.__LISTENS__ = key;
  window.__LISTENS_AS__ = 'talk';
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  var row = function () { return q('.ca-board-list [id$="::' + key + '"]') || q('[id$="::' + key + '"]'); };
  var strip = function () { return q('.ca-sessinsp .ca-live'); };
  var state = function () { return strip() ? all('.ca-live-title, .ca-live-hears', strip()).map(function (e) { return e.textContent; }).join(' | ') : ''; };
  var words = function () { return all('.ca-live-line', strip()).map(function (e) { return e.textContent; }).join(' / '); };
  // The session as the engine would have it next, on the board every window follows.
  var turns = function (over) {
    return window.__TAURI_INTERNALS__.invoke('get_board').then(function (board) {
      board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === key) Object.assign(s, { asks: false, need: null, stalledSince: null }, over); }); });
      board.generatedAt = Date.now();
      window.__emit('board', board);
    });
  };
  var shows = function (title, what) { return until(function () { return state().indexOf(title) === 0; }, 4000, what); };
  var n = 8;
  var say = function (text) { window.__emit('hearing', { session: key, line: ++n, said: '[14:05:0' + (n % 10) + '] You: ' + text }); return until(function () { return words().indexOf(text) >= 0; }, 2000, text); };
  // The engine has told its session of every line so far (listen.rs `Hearing::told`).
  var told = function () { window.__emit('hearing', { session: key, told: n }); return until(function () { return words().indexOf('Waiting for its turn') < 0; }, 2000, 'nothing waiting'); };
  until(row, 20000, 'the row')
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }));
      return until(strip, 8000, 'its strip');
    })
    .then(function () { return turns({ status: 'idle' }); })
    .then(function () { return shows('Listening', 'it listening'); })
    .then(function () {
      check('waiting for you to say something, it listens to your microphone', state() === 'Listening | Your microphone', state());
      check('its row says the microphone’s on, and isn’t a meeting’s', !!q('.ca-listeningchip', row()) && !q('[data-status="listening"], .is-listening', row()));
      return say('Sort the exact matches first.');
    })
    .then(function () { return told(); })
    .then(function () { return turns({ status: 'working' }); })
    .then(function () { return shows('Working', 'it working'); })
    .then(function () {
      check('working, it says what you say goes to it next', state() === 'Working | What you say now goes to it next', state());
      check('and nothing waits until you say something', words().indexOf('Waiting') < 0, words());
      return say('Oh, and update the tests too.');
    })
    .then(function () { return until(function () { return words().indexOf('Waiting for its turn to end') >= 0; }, 2000, 'your words waiting'); })
    .then(function () {
      check('what you say meanwhile is said to wait', true);
      // A call to allow partway: what waited before it still does after.
      return turns({ status: 'needs', need: 'approval', excerpt: 'Bash · npm test' });
    })
    .then(function () { return shows('Needs approval', 'a call to allow partway'); })
    .then(function () { return turns({ status: 'working' }); })
    .then(function () { return shows('Working', 'it working again'); })
    .then(function () {
      check('allowed, and working again, what you said before still waits', words().indexOf('Waiting for its turn to end') >= 0, words());
      return told();
    })
    .then(function () {
      check('told of it, nothing waits', state().indexOf('Working') === 0, state());
      return turns({ status: 'unread' });
    })
    .then(function () { return until(function () { return state().indexOf('Working') < 0; }, 4000, 'its turn over'); })
    .then(function () {
      check('its turn over, nothing waits', words().indexOf('Waiting') < 0 && (state().indexOf('Your turn') === 0 || state().indexOf('Listening') === 0), state() + ' / ' + words());
      return turns({ status: 'needs', asks: true, need: 'reply', excerpt: 'Asks you · Which order should ties sort in?' });
    })
    .then(function () { return shows('Asks you', 'its question'); })
    .then(function () {
      check('asking you something, it shows the question, to answer out loud', state() === 'Asks you | Answer out loud or type' && words().indexOf('Which order should ties sort in?') >= 0, state() + ' / ' + words());
      return turns({ status: 'needs', need: 'approval', excerpt: 'Bash · npm run db:migrate' });
    })
    .then(function () { return shows('Needs approval', 'its call to allow'); })
    .then(function () {
      check('a call to allow is answered by hand, and your words wait', state() === 'Needs approval | Answer by hand; your words wait' && words().indexOf('Waiting until you allow or deny it') >= 0, state() + ' / ' + words());
      check('its row still says the microphone’s on', !!q('.ca-listeningchip', row()));
    })
    .then(done)
    .catch(stopped);
})();
