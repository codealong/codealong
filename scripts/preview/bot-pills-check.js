// Checks what a bot's session's panel adds over its conversation (BotPills.tsx, botConversation.ts):
// its row in the list says its status as what it's doing; what it started that's at work or waits
// on you shows as pills under its status, the one waiting on you first and marked; the pointer
// resting on that one opens a card with what it asks in its own words, what's suggested you answer
// and why, and what
// a click does; a click shows it; and from its session's record, Esc (once the find bar has taken
// its own) and ⌃- go back to the conversation.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-pills-check.js
(function () {
  window.__BOTS__ = { started: true, asks: true };
  localStorage.setItem('codealong.project', 'All projects');
  var pillOf = function (title) { return all('.ca-botpill').filter(function (p) { return p.textContent.indexOf(title) >= 0; })[0]; };
  var mouse = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  // Session 14's reply, in the session the panel shows.
  var inSession = function () {
    var said = all('.ca-botconv-said').filter(function (x) { return /One: the session-signing key rotation/.test(x.textContent); })[0];
    return said && all('.ca-botconv-foot .ca-linkbtn', said).filter(function (b) { return /In the session/.test(b.textContent); })[0];
  };
  say('bot pills check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      check('its row says its status as what it’s doing', /2 at work · 1 asks you/.test(row.textContent), row.textContent.slice(0, 160));
      mouse(row);
      return until(function () { return pillOf('Patch the lodash advisory') && pillOf('Check branch protection') && q('.ca-botconv'); }, 5000, 'its pills');
    })
    .then(function () {
      var pills = all('.ca-botpill');
      var waiting = pills.filter(function (p) { return !!q('.ca-botpill-chip.is-waiting', p); });
      var lodash = pillOf('Patch the lodash advisory');
      check('what it started that’s at work or waits on you shows as pills under its status', !!q('.ca-sessinsp-head .ca-botconv-status + .ca-botpills'), pills.map(function (p) { return p.textContent; }).join(' | '));
      check('one waiting on you is marked, saying what it waits for', /asks you/.test(lodash.textContent) && waiting.indexOf(lodash) >= 0);
      check('the ones waiting on you come first', waiting.length > 0 && pills.slice(0, waiting.length).every(function (p) { return waiting.indexOf(p) >= 0; }), pills.map(function (p) { return p.textContent; }).join(' | '));
      check('the ones at work aren’t marked', [pillOf('Rotate the staging API keys'), pillOf('Check branch protection')].every(function (p) { return p && waiting.indexOf(p) < 0; }));
      check('nor are they lines under its title as well', !all('.ca-sessinsp-kids .ca-sessinsp-kid').some(function (k) { return /Patch the lodash advisory|Rotate the staging API keys/.test(k.textContent); }));
      q('.ca-botpill-chip', lodash).dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
      return until(function () { return q('.ca-botpill-card'); }, 3000, 'its card');
    })
    .then(function (card) {
      check('its card says what it asks in its own words', /lodash 4\.17\.23 fixes the advisory but needs Node 18/.test(card.textContent), card.textContent.slice(0, 200));
      check('and what’s suggested you answer, with why', /Suggested/.test(card.textContent) && /Move CI to Node 20 in this PR/.test((q('.ca-botpill-jev-pick', card) || {}).textContent || '') && /due for Node 20 anyway/.test(card.textContent));
      check('and that a click answers it in its question box', /Click to answer it in its question box/.test(card.textContent));
      inSession().click();
      return until(function () { return q('.ca-botconv-bar') && q('.ca-findbar input'); }, 3000, 'the record, with the find bar on the turn’s words');
    })
    .then(function () {
      press(q('.ca-findbar input'), 'Escape');
      return wait(150);
    })
    .then(function () {
      check('Esc in the find bar is the find bar’s', !q('.ca-findbar input') && !!q('.ca-botconv-bar'));
      if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
      press(document.body, 'Escape');
      return until(function () { return q('.ca-botconv'); }, 3000, 'the conversation, on Esc');
    })
    .then(function () {
      check('Esc goes back from the record to the conversation', !q('.ca-botconv-bar'));
      inSession().click();
      return until(function () { return q('.ca-botconv-bar'); }, 3000, 'the record again');
    })
    .then(function () {
      if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
      press(document.body, '-', { code: 'Minus', ctrlKey: true });
      return until(function () { return q('.ca-botconv'); }, 3000, 'the conversation, on ⌃-');
    })
    .then(function () {
      check('⌃- goes back from the record to the conversation, staying on the session', !q('.ca-botconv-bar') && /Security obligations/.test((q('.ca-sessinsp-title') || {}).textContent || ''));
      q('.ca-botpill-chip', pillOf('Patch the lodash advisory')).click();
      return until(function () { return /Patch the lodash advisory/.test((q('.ca-sessinsp-title') || {}).textContent || ''); }, 3000, 'the session that asks you');
    })
    .then(function () {
      check('a click on its pill shows the session that asks you', true);
      done();
    })
    .catch(stopped);
})();
