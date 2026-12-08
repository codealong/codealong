// Checks that an idle bot waiting on active reporting helpers shows the calm waiting glyph on its
// row, says what helpers it waits on in its header's meta line, and renders the live waiting line
// below its conversation (BotConversation.tsx, Working.tsx `Waiting`, SessionHeader.tsx).
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-waiting-helpers-check.js
(function () {
  window.__BOTS__ = { started: true, asks: true, waitingHelpers: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  say('bot waiting-helpers check: waiting for Sessions');
  until(function () { return rowOf('claude:claude:api-openapi'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      check('the idle bot’s row draws the calm waiting glyph', !!q('.ca-glyph--working.is-waiting, svg[aria-label*="Waiting on 3 helpers"]', row), row.innerHTML.slice(0, 300));
      press(row);
      return until(function () { return q('.ca-botconv .ca-working.is-waiting'); }, 5000, 'the waiting-on-helpers line below the conversation');
    })
    .then(function (line) {
      var panel = q('.ca-sessinsp');
      check('the waiting line says how many helpers it waits on', /Waiting on 3 helpers · 1 needs you/.test(line.textContent), line.textContent);
      var meta = (q('.ca-sessinsp-meta', panel) || {}).textContent || '';
      check('the header’s meta line says the same with how long', /Waiting on 3 helpers · 1 needs you · for/.test(meta), meta);
      done();
    })
    .catch(stopped);
})();
