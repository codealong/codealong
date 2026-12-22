// Checks a bot's multi-question, multi-open asks (BotAsk.tsx): its session waits on you, its row
// says how many asks wait; open asks show inline pointers in the conversation and the docked tray
// above the composer queues extra asks oldest-first, keeps drafts across switches, submits
// structured answers, and dismisses asks cleanly.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-ask-check.js
(function () {
  // This is on a two-line row: one line leaves it to the panel (RowEnd.tsx).
  localStorage.setItem('codealong.sessionRows', 'two');
  window.__BOTS__ = { asking: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('bot ask check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      check('its row says it asks you', /Asks you/.test(row.textContent), row.textContent.slice(0, 160));
      press(row);
      return until(function () { return q('.ca-botask-tray'); }, 5000, 'its open-asks tray above the composer');
    })
    .then(function (tray) {
      var panel = q('.ca-sessinsp');
      var field = q('.ca-composer-field', panel);
      var trayStyle = getComputedStyle(tray);
      var trayRect = tray.getBoundingClientRect();
      var fieldRect = field.getBoundingClientRect();
      check('tray is docked as a sibling of Composer, not nested inside another .ca-composer', !tray.parentElement.closest('.ca-composer'));
      check('tray has rounded corners like SessionApproval', trayStyle.borderTopLeftRadius !== '0px' && trayStyle.borderBottomLeftRadius !== '0px', trayStyle.borderRadius);
      check('tray has no top rule', trayStyle.borderTopWidth === '0px', trayStyle.borderTopWidth);
      check('tray aligns cleanly with the message box width', Math.abs(trayRect.left - fieldRect.left) <= 1 && Math.abs(trayRect.right - fieldRect.right) <= 1, Math.round(trayRect.left) + '–' + Math.round(trayRect.right) + ' vs ' + Math.round(fieldRect.left) + '–' + Math.round(fieldRect.right));
      check('inline conversation shows open-ask pointers', all('.ca-botconv .ca-botask-conv').length === 2, String(all('.ca-botconv .ca-botask-conv').length));
      var past = q('.ca-botconv .ca-botask-past');
      check('answered ask renders as a quiet expandable row on the left', !!past && /Asked you · Boundary & rotation policy/.test(past.textContent), past ? past.textContent : 'missing');
      var bubble = q('.ca-botconv .ca-thread-said.is-you .ca-thread-you.ca-thread-answers');
      var ansRows = bubble ? all('.ca-thread-answered', bubble) : [];
      var ansTops = ansRows.map(function (r) { var first = r.firstElementChild; return first ? Math.round(first.getBoundingClientRect().top) : 0; });
      check('answered multi-question bot ask renders in a right-aligned YourAnswers bubble with each question on its own row', ansRows.length === 3 && ansTops[1] > ansTops[0] && ansTops[2] > ansTops[1], JSON.stringify(ansTops));
      check('long headerless question wraps as muted text, not a chip, inside the bubble', !!bubble && !!q('.ca-thread-asked.is-question', bubble) && bubble.getBoundingClientRect().right <= q('.ca-botconv').getBoundingClientRect().right + 1, bubble ? String(Math.round(bubble.getBoundingClientRect().width)) : 'missing');
      check('oldest ask opens first in the tray', /Image library advisory/.test((q('.ca-botask-title', tray) || {}).textContent || ''), tray.textContent.slice(0, 180));
      var queued = all('.ca-botask-qrow', tray);
      check('second ask waits as a queued row below', queued.length === 1 && /Sweep decisions/.test(queued[0].textContent) && /2 questions/.test(queued[0].textContent), queued.map(function (r) { return r.textContent; }).join('|'));
      // Switch to the multi-question ask, pick question 1, check Recommended badge, then step to question 2.
      queued[0].click();
      return until(function () { return /Sweep decisions/.test((q('.ca-botask-tray .ca-botask-title') || {}).textContent || ''); }, 3000, 'switched to Sweep decisions');
    })
    .then(function () {
      var tray = q('.ca-botask-tray');
      check('recommended choice shows quiet Recommended label', /Recommended/.test((q('.ca-question-rec', tray) || {}).textContent || ''), tray.textContent.slice(0, 220));
      var choices = all('.ca-question-choice', tray);
      choices[0].click();
      return until(function () { return /Which stale advisories/.test((q('.ca-botask-tray .ca-approval-label') || {}).textContent || ''); }, 3000, 'advanced to second question');
    })
    .then(function () {
      var tray = q('.ca-botask-tray');
      var findAnswer = function () {
        return all('.ca-composer-foot button', q('.ca-botask-tray')).filter(function (b) { return /Answer/.test(b.textContent); })[0];
      };
      var before = findAnswer();
      check('Answer stays disabled while a question is still unanswered', !!before && before.disabled, before ? String(before.disabled) : 'missing');
      var choices = all('.ca-question-choice', tray);
      choices[0].click();
      return until(function () { var b = findAnswer(); return b && !b.disabled ? b : null; }, 3000, 'Answer button enables once all questions are picked');
    })
    .then(function (answerBtn) {
      check('Answer button enables once all questions are picked', !!answerBtn && !answerBtn.disabled, answerBtn ? answerBtn.textContent : 'missing');
      answerBtn.click();
      return until(function () { return sent('bot_op').some(function (a) { return a.op && a.op.op === 'answer'; }); }, 3000, 'the structured answer sent');
    })
    .then(function () {
      var op = sent('bot_op').filter(function (a) { return a.op && a.op.op === 'answer'; })[0].op;
      check(
        'answer carries ask_id and all questions in structured answers map',
        op.id === 'b-sec'
          && op.ask_id === 'ask-triage'
          && op.answers
          && op.answers['Rotate the staging signing key today or wait for Monday?'][0] === 'Rotate today'
          && op.answers['Which stale advisories should I close as not affected?'][0] === 'GHSA-8m2c (unused)',
        JSON.stringify(op),
      );
      return until(function () { return /Image library advisory/.test((q('.ca-botask-tray .ca-botask-title') || {}).textContent || ''); }, 3000, 'remaining ask surfaces');
    })
    .then(function () {
      var tray = q('.ca-botask-tray');
      var dismissBtn = all('.ca-composer-foot button', tray).filter(function (b) { return b.textContent.trim() === 'Dismiss'; })[0];
      dismissBtn.click();
      return until(function () { return sent('bot_op').some(function (a) { return a.op && a.op.op === 'dismiss-ask'; }); }, 3000, 'dismiss-ask sent');
    })
    .then(function () {
      var op = sent('bot_op').filter(function (a) { return a.op && a.op.op === 'dismiss-ask'; })[0].op;
      check('dismiss sends dismiss-ask with ask_id', op.id === 'b-sec' && op.ask_id === 'ask-pin-v4', JSON.stringify(op));
      return until(function () { return !q('.ca-botask-tray'); }, 3000, 'tray closes once all asks are handled');
    })
    .then(function () {
      done();
    })
    .catch(stopped);
})();
