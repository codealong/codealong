// The loading screen of server-busy-init.js, with Start fresh pressed and asking before it ends
// the server:
//   PREVIEW_LOADING=1 PREVIEW_INIT=scripts/preview/server-busy-ask-init.js scripts/preview.sh sessions
(function () {
  window.__serverWait = { kind: 'busy', canStop: true, since: Date.now() - (60 + 42) * 1000, load: { level: 'strained', perCpu: 69, cpus: 10, memoryFree: 20, memoryShort: false } };
  window.__emit('server-wait', window.__serverWait);
  var t = setInterval(function () {
    var b = Array.prototype.find.call(document.querySelectorAll('.ca-reading-fresh button'), function (x) { return x.textContent === 'Start fresh…'; });
    if (b) {
      clearInterval(t);
      b.click();
    }
  }, 50);
})();
