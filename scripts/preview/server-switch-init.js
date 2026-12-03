// Shows a board's loading screen as it is while Codealong's server switches to a new build, slowly,
// on a machine short of memory, with Start fresh offered (serverWait.ts), for a screenshot of it
// (server-switch-ask-init.js has it asking before it ends the server):
//   PREVIEW_LOADING=1 PREVIEW_INIT=scripts/preview/server-switch-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'switching', canStop: true, since: Date.now() - (4 * 60 + 12) * 1000, load: { level: 'strained', perCpu: 30, cpus: 10, memoryFree: 5, memoryShort: true } };
  window.__emit('server-wait', window.__serverWait);
})();
