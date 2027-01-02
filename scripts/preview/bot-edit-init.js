// Opens Bot settings for a screenshot of its card (BotCard.tsx, BotRuns.tsx): Release captain's,
// which one schedule wakes, whose times the card has to change; with `window.__EDIT_BOT__ =
// 'Security obligations'` set before, one that several do, which it lists; and with
// `window.__EDIT_BOT_ALL__`, All settings open; with `window.__BOT_TAB__ = 'notes'`, that tab.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-edit-init.js PREVIEW_NAME=bot-edit scripts/preview.sh sessions
(function () {
  window.__BOTS__ = window.__BOTS__ || {};
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  localStorage.setItem('codealong.botAllSettings', window.__EDIT_BOT_ALL__ ? '1' : '0');
  var named = window.__EDIT_BOT__ || 'Release captain';
  var picked = false;
  var tick = setInterval(function () {
    if (document.querySelector('.ca-botdlg')) {
      if (window.__BOT_TAB__) document.querySelector('#ca-botdlg-' + window.__BOT_TAB__ + '-tab').click();
      return clearInterval(tick);
    }
    var row = Array.prototype.filter.call(document.querySelectorAll('.ca-sidebot'), function (b) { return b.textContent.indexOf(named) >= 0; })[0];
    if (row && !picked) {
      picked = true;
      return row.click();
    }
    var face = document.querySelector('.ca-panelhead .ca-botmark');
    if (picked && face) face.click();
  }, 200);
})();
