// Shows Security obligations' conversation (bot-conversation-init.js) with what it said along a
// turn of yours (`window.__BOTS__.along`, fake-tauri.js `botSaid`): its updates folded, the first
// line of them opened, its answer to the message you sent into the turn, and the turn's reply.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-along-init.js PREVIEW_NAME=bot-along scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { started: true, along: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotsBand.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var step = 0;
  var tick = setInterval(function () {
    if (step === 0) {
      var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
      if (!row) return;
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      step = 1;
    } else if (step === 1) {
      var head = Array.prototype.filter.call(document.querySelectorAll('.ca-botconv-quiet-head'), function (h) { return /2 updates/.test(h.textContent); })[0];
      if (!head) return;
      head.click();
      // From the message that began the turn, as the reply being written below stops pulling the
      // conversation down to it.
      [300, 1000, 2000].forEach(function (ms) {
        setTimeout(function () {
          var log = document.querySelector('.ca-botconv');
          if (log) log.scrollTop = Math.max(0, head.getBoundingClientRect().top - log.getBoundingClientRect().top + log.scrollTop - 120);
        }, ms);
      });
      clearInterval(tick);
    }
  }, 50);
})();
