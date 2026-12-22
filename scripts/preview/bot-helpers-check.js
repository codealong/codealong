// Checks that a bot's helper that asks you is listed under the bot's row in Bots with its helpers
// at work on its chip, and not in Needs you, with Started sessions apart (the default), while a session the
// bot started as one of yours stays among the rest of Sessions (boardLists.ts `botTops`), its row
// saying the bot started it (LaneRow.tsx `StartedByChip`).
// bot-started-check.js has Started sessions under their session.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-helpers-check.js
(function () {
  // These chips are a two-line row's: one line leaves them to the panel (RowEnd.tsx).
  localStorage.setItem('codealong.sessionRows', 'two');
  // The session it started, by an earlier session of the bot's, which isn't on the board; in the
  // bot's project, which showing the bot keeps.
  window.__BOTS__ = { started: 'earlier', asks: true };
  localStorage.setItem('codealong.project', 'Northwind');
  localStorage.setItem('codealong.sessionStarted', 'apart');
  var rowOf = function (key) { return all('[id^="row-"]').filter(function (r) { return r.id.slice(-(key.length + 2)) === '::' + key; }); };
  say('bot helpers check: waiting for Sessions');
  until(function () { return window.__BOT_ASKS__ && q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session under Bots')
    .then(function () {
      var key = window.__BOT_ASKS__;
      var rows = rowOf(key);
      check('the helper that asks you is listed once', rows.length === 1, rows.map(function (r) { return r.id; }).join(' '));
      var row = rows[0];
      check('under the bot’s row in Bots', !!row && !!row.closest('.ca-orchestrators') && row.classList.contains('is-nested'), row && row.className);
      check('saying it’s the helper', !!row && /Ask which advisories to waive/.test(row.textContent), row && row.textContent);
      var nested = all('.ca-orchestrators .ca-lane.is-nested').map(function (r) { return r.textContent; });
      // Its helpers at work ride on its row's helpers chip (boardLists.ts `botFamilyListed`).
      check('and not its helpers at work', !nested.some(function (t) { return /Rotate the staging API keys/.test(t); }), nested.join(' | '));
      check('and not in Needs you', !q('.ca-sessionlist [id$="::' + key + '"]'));
      var started = rowOf(window.__BOT_STARTED__);
      check('a session it started stays among the rest', started.length === 1 && !!started[0].closest('.ca-sessionlist') && !started[0].closest('.ca-orchestrators'), started.map(function (r) { return r.id; }).join(' '));
      // Its row names the bot, so it reads as neither yours alone nor a helper (LaneRow.tsx `StartedByChip`).
      var by = started[0] && started[0].querySelector('.ca-startedbychip');
      check('saying the bot started it, by its face', !!by && /Started by/.test(by.textContent) && by.textContent.indexOf('🛡️') >= 0 && /Started by Security obligations/.test(by.title), by ? by.textContent + ' / ' + by.title : started[0] && started[0].textContent);
      check('and no helper chip', !!started[0] && !started[0].querySelector('.ca-helperchip'));
      check('no other row says it', all('.ca-startedbychip').length === 1, String(all('.ca-startedbychip').length));
      if (!by) return done();
      // Its row selected first, a double-click on the chip (a row's chips act on one) selects the bot.
      var botSelected = function () { return q('.ca-orchestrators .is-selected[id$="::claude:claude:api-openapi"]'); };
      var fireOn = function (el, type, detail) { el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, detail: detail })); };
      ['mousedown', 'mouseup', 'click'].forEach(function (t) { fireOn(started[0], t, 1); });
      return until(function () { return started[0].classList.contains('is-selected') && !botSelected(); }, 5000, 'its row selected')
        .then(function () {
          [1, 2].forEach(function (n) { ['mousedown', 'mouseup', 'click'].forEach(function (t) { fireOn(by, t, n); }); });
          fireOn(by, 'dblclick', 2);
          return until(botSelected, 5000, 'the bot selected');
        })
        .then(function () {
          check('a double-click on it shows the bot', true);
          check('in the project it was in', localStorage.getItem('codealong.project') === JSON.stringify('Northwind') || localStorage.getItem('codealong.project') === 'Northwind', localStorage.getItem('codealong.project'));
          done();
        });
    })
    .then(null, stopped);
})();
