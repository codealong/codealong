// Shows Security obligations' conversation (bot-conversation-init.js) at its end, with the files it
// put in front of you (`window.__BOTS__.files`, fake-tauri.js `botHanded`): two pictures in a turn
// its schedule started, which folds, and the page its reply to you is about.
//   PREVIEW_FIXTURE=1 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_INIT=scripts/preview/bot-files-init.js PREVIEW_NAME=bot-files scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { started: true, atWork: true, files: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  // A screenshot's page draws no frames for it to say what's in view by: every picture is.
  delete window.IntersectionObserver;
  var tick = setInterval(function () {
    var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
    if (!row) return;
    clearInterval(tick);
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  }, 50);
})();
