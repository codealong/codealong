// Sessions with the snoozed pins listed: Show N snoozed on Pinned's heading clicked once it's
// there (PinnedSection.tsx), for a screenshot of them in their places among the pins, quieter. Where no
// pinned session is snoozed (the made-up Mac pins none), the first snoozed one that isn't working
// is pinned at the top, with the latest awake one under it. Without this init, a board with a
// snoozed pin shows it out of sight, as the view opens.
//   PREVIEW_INIT=scripts/preview/snoozed-pins-init.js PREVIEW_NAME=snoozed-pins-open scripts/preview.sh sessions
//   PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/snoozed-pins-init.js PREVIEW_NAME=snoozed-pins-open scripts/preview.sh sessions
(function () {
  localStorage.setItem('codealong.view', 'sessions');
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var listed = [];
      board.lanes.forEach(function (l) {
        if (l.hidden || l.device) return;
        l.sessions.forEach(function (s) {
          if (!s.archived && !s.visitor && !s.helper) listed.push(s);
        });
      });
      var asleep = function (s) {
        return s.snoozedUntil != null && s.status !== 'working';
      };
      var pinned = board.pinned || [];
      if (listed.some(function (s) { return asleep(s) && pinned.indexOf(s.key) >= 0; })) return board;
      var sleepy = listed.find(asleep);
      var awake = listed.filter(function (s) { return !asleep(s) && pinned.indexOf(s.key) < 0; }).sort(function (a, b) { return b.lastActivity - a.lastActivity; })[0];
      board.pinned = [sleepy, awake].filter(Boolean).map(function (s) { return s.key; }).concat(pinned);
      return board;
    });
  };
  var clicked = false;
  var seen = new MutationObserver(function () {
    var toggle = document.querySelector('.ca-pinned .ca-bay-action button.ca-linkbtn');
    if (clicked || !toggle) return;
    clicked = true;
    seen.disconnect();
    toggle.click();
  });
  seen.observe(document, { childList: true, subtree: true });
})();
