// Shows a board's loading screen as it is while Codealong's server runs but is too busy to answer,
// on a strained machine, with Start fresh offered (serverWait.ts), for a screenshot of it
// (server-busy-ask-init.js has it asking before it ends the server):
//   PREVIEW_LOADING=1 PREVIEW_INIT=scripts/preview/server-busy-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'busy', canStop: true, since: Date.now() - (60 + 42) * 1000, load: { level: 'strained', perCpu: 69, cpus: 10, memoryFree: 20, memoryShort: false } };
  window.__emit('server-wait', window.__serverWait);
})();
