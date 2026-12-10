// Shows Security obligations asking you something (bot-ask-check.js has the same bots): in the main
// window, its session's panel with the question in its conversation; in the waiting window
// (`waiting` view), its session's card with the question over its box.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-ask-init.js PREVIEW_NAME=bot-ask scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-ask-init.js PREVIEW_NAME=bot-ask-card scripts/preview.sh waiting
(function () {
  window.__BOTS__ = { started: true, asks: true, asking: true };
  localStorage.setItem('codealong.project', 'All projects');
  var steps = 0;
  var tick = setInterval(function () {
    // The waiting window goes on to the next of what waits on you (⌘]) until it shows the bot's.
    if (document.documentElement.classList.contains('is-waiting')) {
      var title = (document.querySelector('.ca-sessinsp-title') || {}).textContent || '';
      if (/Security obligations/.test(title) || steps > 40) return clearInterval(tick);
      steps++;
      var mac = !window.__CODEALONG_PLATFORM__ || window.__CODEALONG_PLATFORM__ === 'mac';
      window.dispatchEvent(new KeyboardEvent('keydown', { key: ']', code: 'BracketRight', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true }));
      return;
    }
    var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
    if (!row) return;
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    clearInterval(tick);
  }, 120);
})();
