// Checks what a bot said along a turn of yours in its conversation (BotConversation.tsx `Updates`,
// botConversation.ts `botRows`): shown in the order it was said, though the log has it in the order
// it was written; its answer to a message you sent while it was at work whole under that message;
// its other updates on the way folded into a line for each run of them, saying how many and the
// latest, which opens to each in full; and the turn's reply once.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-along-check.js
(function () {
  window.__BOTS__ = { started: true, along: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotsBand.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('bot along check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      press(row);
      return until(function () { return q('.ca-botconv .ca-botconv-said'); }, 5000, 'its conversation');
    })
    .then(function () {
      var log = q('.ca-botconv');
      var text = log.textContent;
      var counted = function (h) { var c = q('.ca-botconv-quiet-count', h); return c ? c.textContent : ''; };
      var heads = all('.ca-botconv-quiet-head', log).filter(function (h) { return /^\d+ updates?$/.test(counted(h)); });
      check('its updates on the way fold into a line for each run of them, saying how many', heads.map(counted).join(' | ') === '2 updates | 1 update', all('.ca-botconv-quiet-head', log).map(function (h) { return h.textContent; }).join(' | '));
      if (heads.length !== 2) throw new Error('no line of its updates to open');
      check('a line has the latest of its updates', /Nine are due this month/.test(heads[0].textContent) && !/I’ll check the obligations list/.test(heads[0].textContent), heads[0] && heads[0].textContent);
      var said = all('.ca-botconv-said', log).map(function (x) { return x.textContent; });
      check('its answer to the message you sent into the turn shows whole', said.some(function (t) { return /Will do: the infra repo has two due this month/.test(t); }), said.join(' | '));
      check('the turn’s reply shows once', said.filter(function (t) { return /One: the session-signing key rotation/.test(t); }).length === 1);
      var order = ['Is anything due this month', '2 updates', 'Include the infra repo’s too.', 'Will do: the infra repo', '1 update', 'One: the session-signing key rotation'].map(function (w) { return text.indexOf(w); });
      check('all in the order it was said', order.every(function (at, i) { return at >= 0 && (i === 0 || at > order[i - 1]); }), JSON.stringify(order));
      heads[0].click();
      return until(function () { return q('.ca-botconv-updates', log); }, 3000, 'the opened updates');
    })
    .then(function (open) {
      check('opened, each of its updates shows in full', /I’ll check the obligations list against the schedules\./.test(open.textContent) && /Checking which have a schedule or a helper on them\./.test(open.textContent), open.textContent);
      done();
    })
    .catch(stopped);
})();
