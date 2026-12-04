// Opens Bot settings for a bot whose face is drawn (bot-face-check.js has the same bots), for a
// screenshot of its Face with its picture and Draw again.
//   PREVIEW_FIXTURE=1 PREVIEW_EMBLEMS=drawn PREVIEW_INIT=scripts/preview/bot-face-init.js PREVIEW_NAME=bot-face scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { drawn: true };
  localStorage.setItem('codealong.project', 'All projects');
  var step = 0;
  var tick = setInterval(function () {
    if (step === 0) {
      var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
      if (!row) return;
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      step = 1;
    } else if (step === 1) {
      var bot = Array.prototype.filter.call(document.querySelectorAll('.ca-botface-seg button'), function (b) { return b.textContent === 'Bot'; })[0];
      if (!bot) return;
      bot.click();
      step = 2;
    } else if (step === 2) {
      var edit = Array.prototype.filter.call(document.querySelectorAll('.ca-botface-wrap .ca-botface button'), function (b) { return b.textContent.trim() === 'Edit'; })[0];
      if (!edit) return;
      edit.click();
      clearInterval(tick);
    }
  }, 50);
})();
