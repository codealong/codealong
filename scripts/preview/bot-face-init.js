// Opens Bot settings for a bot whose face is drawn (bot-face-check.js has the same bots), for a
// screenshot of its face with its picture and ↻, and On or Paused at its top; with
// `window.__BOT_TAB__ = 'work'` set before, Its work.
//   PREVIEW_FIXTURE=1 PREVIEW_EMBLEMS=drawn PREVIEW_INIT=scripts/preview/bot-face-init.js PREVIEW_NAME=bot-face scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { drawn: true };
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
      var chip = Array.prototype.filter.call(document.querySelectorAll('.ca-sessinsp-head .ca-botchip'), function (c) { return /bot:security/.test(c.textContent) && /Session/.test(c.getAttribute('title') || ''); })[0];
      if (!chip) return;
      chip.click();
      step = 2;
      if (window.__BOT_TAB__ !== 'work') clearInterval(tick);
    } else if (step === 2) {
      var work = Array.prototype.filter.call(document.querySelectorAll('.ca-botdlg [role="tab"]'), function (t) { return /Its work/.test(t.textContent); })[0];
      if (!work) return;
      work.click();
      clearInterval(tick);
    }
  }, 50);
})();
