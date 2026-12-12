// Checks a session's header's tree of what came of it (SessionHeader.tsx, lineage.ts `cameTree`),
// on a bot's session, and what its panel adds over its conversation (botConversation.ts): its row
// in the list says its status as what it's doing; what it started that's at work or waits on you
// hangs under its title in a tree, the one waiting on you first and marked with what it waits for,
// what's finished folded under Show N finished; the pointer resting on the waiting one opens a
// card with what it asks in its own words, what's suggested you answer and why, and what a click
// does (KinCard.tsx); a click shows it; and from its session's record, Esc (once the find bar has
// taken its own) and ⌃- go back to the conversation.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/helper-tree-check.js
(function () {
  window.__BOTS__ = { started: true, asks: true };
  localStorage.setItem('codealong.project', 'All projects');
  var rowOf = function (title) { return all('.ca-sessinsp-kids .ca-sessinsp-kid').filter(function (p) { return p.textContent.indexOf(title) >= 0; })[0]; };
  var mouse = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  // Session 14's reply, in the session the panel shows.
  var inSession = function () {
    var said = all('.ca-botconv-said').filter(function (x) { return /One: the session-signing key rotation/.test(x.textContent); })[0];
    return said && all('.ca-botconv-show', said)[0];
  };
  say('helper tree check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      check('its row says its status as what it’s doing', /2 at work · 1 asks you/.test(row.textContent), row.textContent.slice(0, 160));
      mouse(row);
      return until(function () { return rowOf('Patch the lodash advisory') && rowOf('Check branch protection') && q('.ca-botconv'); }, 5000, 'its tree');
    })
    .then(function () {
      var rows = all('.ca-sessinsp-kids .ca-sessinsp-kid');
      var waiting = rows.filter(function (p) { return !!q('.ca-insight', p); });
      var lodash = rowOf('Patch the lodash advisory');
      var words = rows.map(function (p) { return p.textContent; }).join(' | ');
      check('what it started that’s at work or waits on you hangs under its title as a tree', !!q('.ca-sessinsp-head .ca-sessinsp-kids') && !q('.ca-botpills'), words);
      check('one waiting on you is marked, saying what it waits for', /Asks you/.test(lodash.textContent) && waiting.indexOf(lodash) >= 0, lodash.textContent);
      check('the ones waiting on you come first', waiting.length > 0 && rows.slice(0, waiting.length).every(function (p) { return waiting.indexOf(p) >= 0; }), words);
      check('the ones at work aren’t marked', [rowOf('Rotate the staging API keys'), rowOf('Check branch protection')].every(function (p) { return p && waiting.indexOf(p) < 0; }));
      check('each but the last goes on down to the next', rows.slice(0, -1).every(function (p) { return p.classList.contains('goes-on'); }));
      var more = q('.ca-sessinsp-kids-more');
      check('what’s finished, if anything, folds under Show N finished', !more || /^Show \d+ finished$/.test(more.textContent.trim()), more && more.textContent);
      var tree = getComputedStyle(q('.ca-sessinsp-kids'));
      check('a long tree scrolls in its place, so the box keeps its own', tree.overflowY === 'auto' && parseFloat(tree.maxHeight) > 0 && parseFloat(tree.maxHeight) <= 200 && !!q('.ca-composer') && q('.ca-composer').getBoundingClientRect().bottom <= window.innerHeight, tree.overflowY + ' ' + tree.maxHeight);
      check('a short tree that fits has neither edge faded', parseFloat(tree.getPropertyValue('--kids-fade-start')) === 0 && parseFloat(tree.getPropertyValue('--kids-fade-end')) === 0, tree.getPropertyValue('--kids-fade-start') + ' / ' + tree.getPropertyValue('--kids-fade-end'));
      q('.ca-sessinsp-kin', lodash).dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
      return until(function () { return q('.ca-kincard'); }, 3000, 'its card');
    })
    .then(function (card) {
      check('its card says what it asks in its own words', /lodash 4\.17\.23 fixes the advisory but needs Node 18/.test(card.textContent), card.textContent.slice(0, 200));
      check('and what’s suggested you answer, with why', /Suggested/.test(card.textContent) && /Move CI to Node 20 in this PR/.test((q('.ca-kincard-jev-pick', card) || {}).textContent || '') && /due for Node 20 anyway/.test(card.textContent));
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
      q('.ca-sessinsp-kin', rowOf('Patch the lodash advisory')).click();
      return until(function () { return /Patch the lodash advisory/.test((q('.ca-sessinsp-title') || {}).textContent || ''); }, 3000, 'the session that asks you');
    })
    .then(function () {
      check('a click on its row shows the session that asks you', true);
      done();
    })
    .catch(stopped);
})();
