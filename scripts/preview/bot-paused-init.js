// Shows Security obligations paused, idle with a message waiting for it, and picks its row, for a
// screenshot of how a paused bot looks on its row, in its header and in the sidebar
// (bot-paused-check.js checks the same).
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-paused-init.js PREVIEW_NAME=bot-paused scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { paused: true, waiting: true, idle: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var tick = setInterval(function () {
    var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
    if (!row) return;
    clearInterval(tick);
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  }, 50);
})();
