// Shows Codealong Dev's New build ready · Switch in the sidebar, a relaunch having kept a new build
// aside (pushed as held.rs `watch` would), for a screenshot (preview.sh's sessions view). With
// `window.__heldSettings = true` set first (PREVIEW_INIT of a file that sets it and includes this
// one), it opens Settings › General at the Version field instead.
//   PREVIEW_INIT=scripts/preview/held-build-init.js PREVIEW_NAME=held-build scripts/preview.sh sessions
//   PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/held-build-init.js PREVIEW_NAME=held-build scripts/preview.sh sessions
(function () {
  window.__update = {
    current: '0.6.0',
    state: 'off',
    behind: { built: '1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b', commits: 3, source: '/Users/me/projects/codealong', laneId: '/Users/me/projects/codealong', checkedAt: Date.now() },
    held: { bundle: '/t/held/Codealong Dev.app', commit: '9f8e7d6c5b4a39281706f5e4d3c2b1a098765432', clean: true, script: '/Users/me/projects/codealong/scripts/relaunch.sh', heldAt: Date.now() },
  };
  var emitted = false;
  var tries = 0;
  var go = setInterval(function () {
    tries += 1;
    if (!emitted && document.querySelector('.ca-side') && window.__emit) {
      window.__emit('update-status', window.__update);
      emitted = true;
      if (!window.__heldSettings) clearInterval(go);
    }
    if (emitted && window.__heldSettings) {
      var field = Array.prototype.filter.call(document.querySelectorAll('.ca-settings-pane .ca-field > span:not(.ca-checkbox)'), function (s) { return s.textContent === 'Version'; })[0];
      var gear = document.querySelector('.ca-side-config');
      if (field) {
        field.scrollIntoView({ block: 'start' });
        clearInterval(go);
      } else if (gear) {
        gear.click();
      }
    }
    if (tries > 300) clearInterval(go);
  }, 50);
})();
