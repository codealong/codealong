// Checks `@` bot mentions in the quick panel (quickMentions.ts, useQuickMentions.ts, Quick.tsx):
// typing `@` lists matching bots (including stand-in bots), Tab completes `@<slug> `, and Enter
// sends the stripped prompt straight to that bot via `send_to_bot` without waiting for Jev.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-bot-mentions-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'Northwind');
  localStorage.removeItem('codealong.quick.archived');
  var BODY = 'Cut a patch release and draft the notes';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'search_text') return Promise.resolve({ hits: [], building: false, off: false });
    if (cmd === 'route_quick') return new Promise(function () {}); // never resolves: proves @ mention needs no Jev wait
    return real(cmd, args, options);
  };

  var input = function () { return document.querySelector('.ca-quick-input textarea'); };
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-quick-scroll .ca-quick-row')); };

  say('quick bot mentions check: waiting for quick panel');
  until(function () { return !!input() && rows().length > 0; }, 20000, 'quick panel rows')
    .then(function () { return wait(200); })
    .then(function () {
      // 1. Typing @rel lists the stand-in bot `Release captain` (`@release`).
      type(input(), '@rel');
      return until(function () { return rows().length === 1 && /Release captain/.test(rows()[0].textContent); }, 5000, '@rel mention candidate');
    })
    .then(function () {
      var first = rows()[0];
      check('typing @rel lists matching bot with @slug handle', first.classList.contains('is-active') && /Release captain/.test(first.textContent) && /@release/.test(first.textContent), first.textContent);
      // 2. Pressing Tab completes `@release ` in the input.
      key(input(), { key: 'Tab', code: 'Tab' });
      return until(function () { return input().value === '@release '; }, 3000, 'Tab completion');
    })
    .then(function () {
      check('Tab completes @release with trailing space', input().value === '@release ', input().value);
      check('empty @release prompt shows waiting subtitle and does not send on Enter', rows().length === 1 && /Hand to Release captain/.test(rows()[0].textContent) && /Type a message/.test(rows()[0].textContent), rows()[0] && rows()[0].textContent);
      key(input(), { key: 'Enter' });
      return wait(150);
    })
    .then(function () {
      check('Enter with empty prompt after @release does not send', sent('send_to_bot').length === 0, JSON.stringify(sent('send_to_bot')));
      // 3. Typing prompt after `@release ` and pressing Enter sends stripped body via `send_to_bot`.
      type(input(), '@release ' + BODY);
      return until(function () { return rows().length === 1 && /Hand to Release captain/.test(rows()[0].textContent) && !/Type a message/.test(rows()[0].textContent); }, 3000, 'Hand to Release captain ready');
    })
    .then(function () {
      key(input(), { key: 'Enter' });
      return until(function () { return sent('send_to_bot').length === 1; }, 5000, 'send_to_bot called');
    })
    .then(function () {
      var call = sent('send_to_bot')[0];
      check('Enter sends stripped prompt directly to mentioned bot without Jev', call && call.id === 'b-rel' && call.text === BODY, JSON.stringify(call));
      done();
    })
    .catch(function (e) { check('ran', false, String(e)); done(); });
})();
