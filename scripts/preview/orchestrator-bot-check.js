// Checks a bot that keeps watch (orchestrate.rs `bot`; orchestrators.ts `leadRows`,
// `orchestratorActions`): under its project its session leads Sessions once, its face over it
// says whose bot's session it is and what it keeps watch over, with no lines over its title, and
// its menu looks now, starts it afresh once, and stops it keeping watch beside them, which removes
// its watch and leaves the session where it is, its bot's; Mark as done and Archive are there, as
// for any bot's session.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/orchestrator-bot-check.js
(function () {
  window.__ORCHESTRATES__ = { project: '$first', bot: true };
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var keyOf = function (row) { return row.id.slice(row.id.indexOf('::') + 2); };
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('orchestrator bot check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id^="row-"]'); }, 20000, 'the orchestrator section')
    .then(function (row) {
      var key = keyOf(row);
      var listed = all('[id^="row-"]').filter(function (r) { return keyOf(r) === key; });
      check('its session is listed once', listed.length === 1, listed.map(function (r) { return r.id; }).join(' '));
      press(row);
      return until(function () { return all('.ca-panelhead .ca-botmark').filter(function (c) { return /Session/.test(c.title); })[0]; }, 5000, 'its face over its session').then(function (face) { return { row: row, face: face }; });
    })
    .then(function (it) {
      var row = it.row;
      check('its face says whose bot’s session it is', /^bot:/.test(it.face.title), it.face.title);
      check('and what it keeps watch over', /keeps watch over/.test(it.face.title), it.face.title);
      check('with no lines over its title', !q('.ca-sessinsp-head .ca-sessinsp-kin.is-bot') && !q('.ca-sessinsp-head .ca-sessinsp-kin.is-orchestrator'));
      rightClick(row);
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      ['Look now', 'Start afresh', 'Stop keeping watch', 'Mark as done', 'Archive'].forEach(function (l) { check('its menu has ' + l, labels.indexOf(l) >= 0, labels.join(' | ')); });
      check('its menu has Snooze', labels.some(function (l) { return l.indexOf('Snooze › ') === 0; }), labels.join(' | '));
      check('Start afresh once', labels.filter(function (l) { return l === 'Start afresh'; }).length === 1, labels.join(' | '));
      check('Stop keeping watch beside Look now, before Mark as done', labels.indexOf('Stop keeping watch') < labels.indexOf('Mark as done'), labels.join(' | '));
      var snoozeBtn = all('.ca-panelhead .ca-hotkey').find(function (b) { return /Snooze/.test(b.textContent); });
      check('its head’s Snooze button is enabled', !!snoozeBtn && !snoozeBtn.disabled, snoozeBtn ? snoozeBtn.outerHTML : 'no snooze button');
      menuItem('Stop keeping watch')();
      return until(function () { return calls('schedule_op').length > 0; }, 5000, 'its schedule changed');
    })
    .then(function () {
      var ops = sent('schedule_op').map(function (a) { return a.op; });
      check('stopping removes its watch', ops.some(function (o) { return o.op === 'remove' && /^orch-/.test(o.id); }), JSON.stringify(ops));
      check('and marks nothing done', sent('session_done').length === 0, JSON.stringify(sent('session_done')));
      check('its session stays listed', !!q('.ca-orchestrators [id^="row-"]'));
    })
    .then(done)
    .catch(stopped);
})();
