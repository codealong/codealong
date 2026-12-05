// Checks that, with Started sessions under their session, a session a bot's session started as one
// of yours (`codealong start`, no `--helper`) is listed under the bot's row in Bots, with its
// helpers, and not again among the rest of Sessions (bots.ts `startedUnderBots`).
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-started-check.js
(function () {
  window.__BOTS__ = { started: true };
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.sessionStarted', 'under');
  var rowOf = function (key) { return all('[id^="row-"]').filter(function (r) { return r.id.slice(-(key.length + 2)) === '::' + key; }); };
  say('bot started check: waiting for Sessions');
  until(function () { return window.__BOT_STARTED__ && q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session under Bots')
    .then(function () {
      var key = window.__BOT_STARTED__;
      var rows = rowOf(key);
      check('the session it started is listed once', rows.length === 1, rows.map(function (r) { return r.id; }).join(' '));
      var row = rows[0];
      check('under the bot’s row in Bots', !!row && !!row.closest('.ca-orchestrators') && row.classList.contains('is-nested'), row && row.className);
      check('saying it’s the session it started', !!row && /Patch the lodash advisory/.test(row.textContent), row && row.textContent);
      var nested = all('.ca-orchestrators .ca-lane.is-nested').map(function (r) { return r.textContent; });
      check('beside its helpers at work', nested.some(function (t) { return /Rotate the staging API keys/.test(t); }), nested.join(' | '));
      check('and not among the rest', !q('.ca-sessionlist [id$="::' + key + '"]'));
      done();
    }, stopped);
})();
