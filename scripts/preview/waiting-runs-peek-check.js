// Checks what waits for a session's turn to end in the bar's peek (cardHost.ts `useLiveSession`,
// SessionCard.tsx, WaitingRuns.tsx), as the main window has it: an alert sent to a bot whose session
// is at work shows under its conversation, over its box, saying where it's from.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh peek '' scripts/preview/waiting-runs-peek-check.js
(function () {
  window.__BOTS__ = { waiting: true };
  localStorage.setItem('codealong.preview.peek', 'claude:claude:api-openapi');
  say('waiting runs peek check: waiting for the peek');
  until(function () { return q('.ca-waitingrun'); }, 20000, 'what waits for its turn to end, in the peek')
    .then(function (run) {
      check('it says where it’s from', /Sent to Security obligations/.test(run.textContent), run.textContent);
      check('and what it says', /A new advisory showed up/.test(run.textContent));
      var box = q('.ca-composer');
      check('it’s over the box', !!box && !!(run.compareDocumentPosition(box) & Node.DOCUMENT_POSITION_FOLLOWING));
      done();
    }, stopped);
})();
