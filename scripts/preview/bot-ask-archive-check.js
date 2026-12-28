// Checks a bot's ask whose choice archives stale idle sessions (BotArchiveChoice.tsx in
// BotAsk.tsx's tray): the archive card sits apart from plain choices with clickable session links
// and per-session checkboxes; unchecking a session updates the button and sends only the checked
// keys to `bot_archive`; Answer stays disabled until a plain choice is picked; a refusal says why
// on the card and leaves the button enabled; archiving shows the confirmation in place of the
// button without sending `bot_op`.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-ask-archive-check.js
(function () {
  window.__BOTS__ = { archiving: true };
  localStorage.setItem('codealong.project', 'All projects');
  var refuse = true;
  mockInvoke({
    bot_archive: function (args) {
      if (refuse) return Promise.reject(new Error('Nothing was archived: “Remove the old navigation” stayed open (working now).'));
      return { message: 'Archived “Remove the old navigation”.', archived: args.keys, already: [], kept: [] };
    },
  });
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('bot ask archive check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      press(row);
      return until(function () { return q('.ca-botask-tray .ca-askarchive-go'); }, 5000, 'the archive card’s button in the ask’s tray');
    })
    .then(function (go) {
      var card = q('.ca-askarchive');
      check('the archive choice sits apart from the plain choices', (q('.ca-askarchive-option', card) || {}).textContent === 'Archive ready sessions' && all('.ca-question-choice').every(function (c) { return !/Archive ready sessions/.test(c.textContent); }), all('.ca-question-choice').map(function (c) { return c.textContent; }).join(' | '));
      check('the ask’s context includes a clickable session link to revisit', !!q('.ca-botask-context a.ca-sesslink'), (q('.ca-botask-context') || {}).innerHTML);
      check('each offered session has a clickable link and checkbox', all('.ca-askarchive-row a.ca-sesslink', card).length === 2 && all('.ca-askarchive-row input[type="checkbox"]', card).length === 2, card.textContent);
      check('its button counts both offered sessions initially', go.textContent === 'Archive 2 sessions', go.textContent);
      var style = getComputedStyle(card);
      check('it looks apart from a plain choice: a 3px accent rule at its left', style.borderLeftWidth === '3px', style.borderLeftWidth);
      var answer = all('.ca-composer-foot button', q('.ca-botask-tray')).filter(function (b) { return /Answer/.test(b.textContent); })[0];
      check('Answer waits for a plain choice', answer && answer.disabled, answer ? String(answer.disabled) : 'missing');
      // Uncheck the second session by clicking its visible checkbox face (real mouse path) and
      // verify the exclusion survives folding and reopening the tray.
      var faces = all('.ca-askarchive-row .ca-checkbox-face', card);
      faces[1].click();
      return until(function () { return q('.ca-askarchive-go')?.textContent === 'Archive 1 of 2 sessions'; }, 3000, 'button updated after clicking checkbox face');
    })
    .then(function () {
      q('.ca-botask-tray .ca-approval-fold').click();
      return until(function () { return q('.ca-botask-tray .ca-approval-folded'); }, 3000, 'tray folded');
    })
    .then(function (folded) {
      folded.click();
      return until(function () { return q('.ca-askarchive-go'); }, 3000, 'tray reopened');
    })
    .then(function (go) {
      var checks = all('.ca-askarchive-row input[type="checkbox"]', q('.ca-askarchive'));
      check('unchecking survives folding and reopening', go.textContent === 'Archive 1 of 2 sessions' && checks[0].checked && !checks[1].checked, go.textContent + ' | ' + checks.map(function (c) { return c.checked; }).join(','));
      go.click();
      return until(function () { return q('.ca-askarchive-note.is-error'); }, 3000, 'the refusal on the card');
    })
    .then(function (note) {
      check('a refusal says why on the card', /stayed open \(working now\)/.test(note.textContent), note.textContent);
      check('bot_archive was called with only the checked key', sent('bot_archive').length === 1 && sent('bot_archive')[0].bot === 'b-sec' && sent('bot_archive')[0].ask === 'ask-archive' && JSON.stringify(sent('bot_archive')[0].keys) === JSON.stringify(['claude:claude:old-nav']), JSON.stringify(sent('bot_archive')));
      var go = q('.ca-askarchive-go');
      check('its button stays enabled to retry', go && !go.disabled, go ? 'disabled' : 'missing');
      refuse = false;
      go.click();
      return until(function () { return q('.ca-askarchive.is-done'); }, 3000, 'the archive done');
    })
    .then(function (card) {
      check('archiving says what came of it in place of its button', /Archived “Remove the old navigation”/.test(card.textContent) && !q('.ca-askarchive-go'), card.textContent);
      check('no bot_op answer was sent for it', sent('bot_op').length === 0, JSON.stringify(sent('bot_op')));
      done();
    })
    .catch(stopped);
})();
