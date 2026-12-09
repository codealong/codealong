// Shows Security obligations' conversation in its session's panel (bot-conversation-check.js has
// the same bots): its status under its name, a post with what it's about, quiet turns folded, a
// reply, a turn that failed, and its reply to your last question as it's written. With
// `window.__BOT_SHOW__ = 'quiet'` set before, its start, with the first quiet turns opened; with
// 'session', its session's record under the bar back to the conversation; with 'pill', the card of
// the row in its header's tree of the session it started that asks you something.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-conversation-init.js PREVIEW_NAME=bot-conversation scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { started: true, asks: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotsBand.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var step = 0;
  var tick = setInterval(function () {
    if (step === 0) {
      var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
      if (!row) return;
      window.__stream = { key: window.__BOT_KEY__, text: 'Two things, and neither needs you yet. Branch protection is on 9 of 11 repos, and its helper expects the last two tonight. The lodash patch is waiting on' };
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      step = 1;
    } else if (step === 1) {
      var quiet = document.querySelector('.ca-botconv-quiet-head');
      if (!quiet) return;
      if (window.__BOT_SHOW__ === 'quiet') {
        quiet.click();
        // From its start, where the first of them are.
        setTimeout(function () { var log = document.querySelector('.ca-botconv'); if (log) log.scrollTop = 0; }, 300);
      }
      if (window.__BOT_SHOW__ === 'pill') {
        var pill = Array.prototype.filter.call(document.querySelectorAll('.ca-sessinsp-kid'), function (k) { return !!k.querySelector('.ca-insight'); })[0];
        pill = pill && pill.querySelector('.ca-sessinsp-kin');
        if (pill) pill.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
      }
      if (window.__BOT_SHOW__ === 'session') {
        // Session 14's reply, in the session the panel shows.
        var said14 = Array.prototype.filter.call(document.querySelectorAll('.ca-botconv-said'), function (x) { return /One: the session-signing key rotation/.test(x.textContent); })[0];
        var show = said14 && said14.querySelector('.ca-botconv-show');
        if (show) show.click();
      }
      clearInterval(tick);
    }
  }, 50);
})();
