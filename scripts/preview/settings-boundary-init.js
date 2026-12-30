// Opens Settings › Boundaries for a screenshot of boundary cards (boundary.rs): commercial/any
// tags, decisions and emblems rows, and a non-qualifying member warning line. When the snapshot
// has no boundaries configured (such as the made-up Mac fixture), seeds two sample boundaries so
// the cards render in both light and dark previews.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/settings-boundary-init.js PREVIEW_NAME=settings-boundary scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/settings-boundary-init.js PREVIEW_NAME=settings-boundary-dark scripts/preview.sh sessions
(function () {
  var real = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke;
  if (real) {
    window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
      var p = real(cmd, args, options);
      if (cmd === 'get_config') {
        return p.then(function (view) {
          if (view && view.config && (!view.config.boundaries || !view.config.boundaries.length)) {
            var next = Object.assign({}, view.config, {
              boundaries: [
                { name: 'authorized', accounts: ['claude', 'codex'], require_commercial: true, decisions: 'jev', emblems: 'codex', share_teams: ['Northwind'] },
                { name: 'client-alpha', accounts: ['claude2'], require_commercial: false, decisions: 'none', emblems: 'emoji' },
              ],
            });
            return Object.assign({}, view, { config: next });
          }
          return view;
        });
      }
      if (cmd === 'board' || cmd === 'get_board') {
        return p.then(function (b) {
          if (b && (!b.signIns || !b.signIns.length)) {
            return Object.assign({}, b, {
              signIns: [
                { account: 'claude', email: 'sam@northwind.example', organization: 'org_1', organizationName: 'Northwind', plan: 'team', commercial: true, verified: true, asOf: Date.now() },
                { account: 'codex', email: 'sam@personal.example', organization: null, organizationName: null, plan: 'plus', commercial: false, verified: true, asOf: Date.now() },
              ],
            });
          }
          return b;
        });
      }
      return p;
    };
  }
  var button = function (label) { return Array.prototype.filter.call(document.querySelectorAll('button'), function (b) { return b.textContent.trim() === label; })[0]; };
  var step = 0;
  var go = setInterval(function () {
    if (step === 0 && document.querySelector('.ca-side-config')) {
      document.querySelector('.ca-side-config').click();
      step = 1;
    } else if (step === 1 && button('Boundaries')) {
      button('Boundaries').click();
      step = 2;
    } else if (step === 2 && document.querySelector('.ca-settings-intro h3') && document.querySelector('.ca-settings-intro h3').textContent.trim() === 'Boundaries') {
      clearInterval(go);
    }
  }, 100);
})();
