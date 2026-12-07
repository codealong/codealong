// Checks a bot's question to you (BotAsk.tsx): its session waits on you, its row saying it asks
// you; the question shows where it was asked in the bot's conversation, with the choices it
// offers and a box for an answer of your own; a choice goes to the bot as your answer to that
// question, and the card then says what you answered.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-ask-check.js
(function () {
  window.__BOTS__ = { asking: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('bot ask check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      check('its row says it asks you', /Asks you/.test(row.textContent), row.textContent.slice(0, 160));
      press(row);
      return until(function () { return q('.ca-botconv .ca-botask'); }, 5000, 'its question in its conversation');
    })
    .then(function (card) {
      check('the question shows in its words', /fixed upstream only in v5/.test(card.textContent), card.textContent.slice(0, 200));
      var choices = all('.ca-botask-choices button', card).map(function (b) { return b.textContent.trim(); });
      check('with the choices it offers', choices.join('|') === 'Upgrade to v5 now|Pin v4 and wait', choices.join('|'));
      check('and a box for an answer of your own', !!q('.ca-botask-own input', card));
      all('.ca-botask-choices button', card).filter(function (b) { return /Pin v4/.test(b.textContent); })[0].click();
      return until(function () { return sent('bot_op').some(function (a) { return a.op && a.op.op === 'answer'; }); }, 3000, 'the answer sent');
    })
    .then(function () {
      var op = sent('bot_op').filter(function (a) { return a.op && a.op.op === 'answer'; })[0].op;
      check('a choice goes to the bot as your answer to that question', op.id === 'b-sec' && op.text === 'Pin v4 and wait' && typeof op.at === 'number', JSON.stringify(op));
      return until(function () { return q('.ca-botask.is-answered'); }, 3000, 'the card answered');
    })
    .then(function (card) {
      check('then it says what you answered', /You answered: Pin v4 and wait/.test(card.textContent), card.textContent);
      check('and offers no more choices', !q('.ca-botask-choices', card));
      done();
    })
    .catch(stopped);
})();
