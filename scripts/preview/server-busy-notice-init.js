// Shows a board as it is once Codealong's server, which the window had a board from, has gone
// quiet, too busy to answer, for a minute and more: the notice it gives at the end of the usage bar
// (serverWait.ts `busyNotice`), opened, with Start fresh, for a screenshot of it. The window reads
// the wait once its board is in (useServerWait.ts `useBusyNotice`):
//   PREVIEW_INIT=scripts/preview/server-busy-notice-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'busy', canStop: true, since: Date.now() - (60 + 42) * 1000, load: { level: 'strained', perCpu: 69, cpus: 10, memoryFree: 20, memoryShort: false } };
  var t = setInterval(function () {
    var open = document.querySelector('.ca-notice-open');
    if (open) {
      clearInterval(t);
      open.click();
    }
  }, 250);
})();
