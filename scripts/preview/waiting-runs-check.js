// Checks what waits for a session's turn to end (WaitingRuns.tsx, schedules.ts `waitingRunsFor`):
// an alert sent to a bot whose session is at work shows under its conversation, over its box,
// saying where it's from, why it came and when it goes, and Send now and Drop ask the engine to send
// it into the turn or drop it (`schedule_op` send-waiting, drop-waiting), by the bot's id.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/waiting-runs-check.js
(function () {
  window.__BOTS__ = { waiting: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var ops = function () { return sent('schedule_op').map(function (a) { return a.op; }); };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  say('waiting runs check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      press(row);
      return until(function () { return q('.ca-waitingrun'); }, 5000, 'what waits for its turn to end');
    })
    .then(function (run) {
      check('it says where it’s from', /Sent to Security obligations/.test(run.textContent), run.textContent);
      check('why it came', /GHSA-9q2x/.test(run.textContent));
      check('what it says', /A new advisory showed up/.test(run.textContent));
      check('and when it goes', /Goes once its turn ends/.test(run.textContent));
      var box = q('.ca-composer');
      check('it’s over the box', !!box && !!(run.compareDocumentPosition(box) & Node.DOCUMENT_POSITION_FOLLOWING));
      buttonOf(run, 'Send now').click();
      return until(function () { return ops().length > 0; }, 5000, 'Send now asked');
    })
    .then(function () {
      check('Send now sends it into the turn', ops().some(function (o) { return o.op === 'send-waiting' && o.id === 'b-sec'; }), JSON.stringify(ops()));
      // Once Send now has come back, its buttons are there again.
      return until(function () { var d = buttonOf(q('.ca-waitingrun'), 'Drop'); return d && !d.disabled && d; }, 5000, 'Drop, once Send now came back').then(function (drop) {
        drop.click();
        return until(function () { return ops().length > 1; }, 5000, 'Drop asked');
      });
    })
    .then(function () {
      check('Drop drops it', ops().some(function (o) { return o.op === 'drop-waiting' && o.id === 'b-sec'; }), JSON.stringify(ops()));
      done();
    }, stopped);
})();
