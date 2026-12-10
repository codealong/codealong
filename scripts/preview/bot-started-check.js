// Checks that, with Started sessions under their session, a session a bot's session started as one
// of yours (`codealong start`, no `--helper`) is listed under the bot's row in Bots, with its
// helpers, the one that asks you among them, and none of them again among the rest of Sessions
// (boardLists.ts `botTops`), and is dragged as it would be there (to pin it, or to the desktop).
// bot-helpers-check.js has Started sessions apart.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-started-check.js
(function () {
  window.__BOTS__ = { started: true, asks: true };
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
      // Its place under the bot says who started it, so its row doesn't (LaneRow.tsx `StartedByChip`).
      check('with no started-by chip', !!row && !row.querySelector('.ca-startedbychip'));
      var nested = all('.ca-orchestrators .ca-lane.is-nested').map(function (r) { return r.textContent; });
      // Its helpers at work ride on its row's helpers chip (boardLists.ts `botFamilyListed`).
      check('and not its helpers at work', !nested.some(function (t) { return /Rotate the staging API keys/.test(t); }), nested.join(' | '));
      check('and not among the rest', !q('.ca-sessionlist [id$="::' + key + '"]'));
      var asks = rowOf(window.__BOT_ASKS__);
      check('its helper that asks you is under it too, once', asks.length === 1 && !!asks[0].closest('.ca-orchestrators') && asks[0].classList.contains('is-nested'), asks.map(function (r) { return r.id + ' ' + r.className; }).join(' '));
      // Pressed and moved, it's held as a row of the list is, and telling the engine its card.
      var from = window.__calls.length;
      var r = row.getBoundingClientRect();
      var at = function (type, y) { (type === 'pointerdown' ? row : window).dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: r.left + r.width / 2, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' })); };
      at('pointerdown', r.top + 8);
      at('pointermove', r.top + 40);
      return wait(50).then(function () {
        var told = window.__calls.slice(from).filter(function (c) { return c[0] === 'drag_to_desktop'; });
        check('it drags as in the list', !!q('.ca-dragghost') && told.length === 1 && told[0][1].pin.key === key, JSON.stringify(told.map(function (c) { return c[1]; })));
        at('pointercancel', r.top + 40);
        done();
      });
    })
    .then(null, stopped);
})();
