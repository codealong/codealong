// Opens New bot's page (BotNew.tsx) for a screenshot; with `window.__NEW_BOT_JOB__` set before, that
// job picked; with `window.__NEW_BOT_WORDS__`, those words in its box, and `__NEW_BOT_FILL__` the
// rest worked out from them; and with `window.__NEW_BOT_ALL__`, All settings open.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-new-init.js PREVIEW_NAME=bot-new scripts/preview.sh sessions
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var tick = setInterval(function () {
    var page = document.querySelector('.ca-botdlg');
    if (!page) return void (document.querySelector('.ca-side-newbot') || { click: function () {} }).click();
    clearInterval(tick);
    var job = Array.prototype.filter.call(page.querySelectorAll('.ca-botnew-job strong'), function (b) { return b.textContent === window.__NEW_BOT_JOB__; })[0];
    if (job) job.closest('button').click();
    if (window.__NEW_BOT_WORDS__) {
      var box = page.querySelector('.ca-botform-ask textarea');
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, window.__NEW_BOT_WORDS__);
      box.dispatchEvent(new Event('input', { bubbles: true }));
      if (window.__NEW_BOT_FILL__) setTimeout(function () {
        Array.prototype.filter.call(page.querySelectorAll('button'), function (b) { return b.textContent.trim() === 'Fill in the rest'; })[0].click();
      }, 300);
    }
    if (window.__NEW_BOT_ALL__) page.querySelector('.ca-botform-all').open = true;
  }, 50);
})();
