// Shows Security obligations asking whether to archive stale idle sessions (BotArchiveChoice.tsx
// in BotAsk.tsx's tray) alongside a clickable revisit link. `window.__ARCHIVE_STATE__`, set by a
// line before this file, picks what the card shows: `open` (default), `working`, `archived`,
// `refused`, `stale`, or `answered`.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-ask-archive-init.js PREVIEW_NAME=bot-ask-archive-light scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/bot-ask-archive-init.js PREVIEW_NAME=bot-ask-archive-dark scripts/preview.sh sessions
(function () {
  var state = window.__ARCHIVE_STATE__ || 'open';
  window.__BOTS__ = { started: true, archiving: state === 'stale' ? 'stale' : state === 'answered' ? 'answered' : true };
  localStorage.setItem('codealong.project', 'All projects');
  mockInvoke({
    bot_archive: function (args) {
      if (state === 'working') return new Promise(function () {});
      if (state === 'refused') return Promise.reject(new Error('Nothing was archived: “Remove the old navigation” stayed open (working now).'));
      return { message: 'Archived ' + (args.keys || []).length + ' sessions.', archived: args.keys || [], already: [], kept: [] };
    },
  });
  var clicks = state === 'working' || state === 'archived' || state === 'refused';
  var steps = 0;
  var tick = setInterval(function () {
    if (steps++ > 80) return clearInterval(tick);
    if (document.documentElement.classList.contains('is-waiting')) {
      var title = (document.querySelector('.ca-sessinsp-title') || {}).textContent || '';
      if (!/Security obligations/.test(title)) {
        var mac = !window.__CODEALONG_PLATFORM__ || window.__CODEALONG_PLATFORM__ === 'mac';
        window.dispatchEvent(new KeyboardEvent('keydown', { key: ']', code: 'BracketRight', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true }));
        return;
      }
    } else if (!document.querySelector('.ca-botconv')) {
      var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
      if (row) row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return;
    }
    if (!clicks) return clearInterval(tick);
    var go = document.querySelector('.ca-askarchive-go');
    if (!go) return;
    go.click();
    clearInterval(tick);
  }, 120);
})();
