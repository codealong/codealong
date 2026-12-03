// Shows a board's loading screen as it is while Codealong's server switches to a new build, slowly,
// on a machine short on memory (serverWait.ts), for a screenshot of it:
//   PREVIEW_LOADING=1 PREVIEW_INIT=scripts/preview/server-switch-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'switching', since: Date.now() - (4 * 60 + 12) * 1000, load: { level: 'strained', perCpu: 30, cpus: 10, memoryFree: 5, memoryShort: true } };
  window.__emit('server-wait', window.__serverWait);
})();
