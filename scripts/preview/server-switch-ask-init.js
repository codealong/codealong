// The loading screen of server-switch-init.js, with Start fresh pressed and asking before it ends
// the server:
//   PREVIEW_LOADING=1 PREVIEW_INIT=scripts/preview/server-switch-ask-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'switching', canStop: true, since: Date.now() - (4 * 60 + 12) * 1000, load: { level: 'strained', perCpu: 30, cpus: 10, memoryFree: 5, memoryShort: true } };
  window.__emit('server-wait', window.__serverWait);
  var t = setInterval(function () {
    var b = Array.prototype.find.call(document.querySelectorAll('.ca-reading-fresh button'), function (x) { return x.textContent === 'Start fresh…'; });
    if (b) {
      clearInterval(t);
      b.click();
    }
  }, 50);
})();
