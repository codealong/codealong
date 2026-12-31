// Checks Jev's dedicated `bot` decision question combined with `session` picks in the quick panel
// (route.ts, QuickRows.tsx, useQuickActions.ts): a stand-in bot with no session is first of who could
// take the prompt when Jev picks it over standalone, ⏎ staying Start's, and ⌘1 sends via
// `send_to_bot`.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-bot-routing-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'Kestrel');
  localStorage.removeItem('codealong.quick.archived');
  var PROMPT = 'Cut the next patch release and update the changelog';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'search_text') return Promise.resolve({ hits: [], building: false, off: false });
    if (cmd === 'route_quick') {
      return Promise.resolve({
        action: 'start',
        actions: [['start', 0.9], ['send', 0.1]],
        sessions: [],
        noSession: 1,
        lanes: [{ id: '/kestrel/app', p: 0.9 }],
        repos: [{ id: 'Kestrel/app', p: 0.9 }],
        ownWorktree: 0,
        ownWorktreeAsked: 0,
        habit: { new: 0, of: 0 },
        duplicate: null,
        bots: [{ id: 'b-rel', p: 0.85 }],
        standalone: 0.15,
        model: 'jev-test',
        ms: 42,
        inputTokens: 800,
      });
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.decisions = Object.assign({}, board.decisions, { quick_panel: true });
      return board;
    });
  };

  var input = function () { return document.querySelector('.ca-quick-input textarea'); };
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-quick-scroll .ca-quick-row')); };

  say('quick bot routing check: waiting for quick panel');
  until(function () { return !!input(); }, 20000, 'quick panel input')
    .then(function () { return wait(200); })
    .then(function () {
      type(input(), PROMPT);
      return until(function () { return rows().some(function (r) { return /Release captain/.test(r.textContent); }); }, 8000, 'suggested stand-in bot row');
    })
    .then(function () {
      var first = rows()[0];
      check('the bot Jev suggests is listed first, with combined probability', first && /Release captain/.test(first.textContent) && /77%/.test(first.textContent), first && first.textContent);
      check('and ⏎ is Start’s, however likely', quickBox.lit() && !first.classList.contains('is-active'));
      key(window, { key: '1', code: 'Digit1', metaKey: true });
      return until(function () { return sent('send_to_bot').length > 0; }, 5000, 'send_to_bot called');
    })
    .then(function () {
      var call = sent('send_to_bot')[0];
      check('⌘1 delivers via send_to_bot', call && call.id === 'b-rel' && call.text === PROMPT, JSON.stringify(call));
      done();
    })
    .catch(function (e) { check('ran', false, String(e)); done(); });
})();
