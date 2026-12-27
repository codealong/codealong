// Checks that a session on another Mac can be called from here (menus.ts `callee`): its menu has
// Talk, the sound wave is whole beside its box's microphone, and either asks for the call window with the
// key that names its Mac, which is how the engine knows where to ask (call/far.rs).
// @fixture-run: PREVIEW_VOICE=1 PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-call-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_VOICE=1 PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-call-check.js
(function () {
  // This runs before the app's script: the first session on the Mac mini is Your turn.
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var picked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'open_call') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(null);
    }
    var p = real(cmd, args, options);
    if (cmd !== 'devices') return p;
    return p.then(function (view) {
      (view.lanes || []).forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (picked || l.device.short !== '9f8e7d6c5b' || s.visitor || s.helper) return;
          Object.assign(s, { status: 'unread', statusSince: Date.now() - 10 * 60e3, lastActivity: Date.now() - 10 * 60e3, archived: false, asks: false, snoozedUntil: undefined, title: 'Far A' });
          picked = { key: s.key, lane: l.id };
        });
      });
      return view;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var wave = function () { return q('.ca-sessinsp .ca-composer button[aria-label="Talk"]'); };
  var asked = function () { return calls('open_call').map(function (c) { return c[1].with; }); };

  until(function () { return !!row(); }, 20000, 'the Mac mini’s session (run with PREVIEW_DEVICES)')
    .then(function () { return wait(300); })
    .then(function () { return menuOf(row()); })
    .then(function (labels) {
      check('its menu has Talk', labels.indexOf('Talk') >= 0, labels.join(' | '));
      menuItem('Talk')();
      return until(function () { return asked().length === 1; }, 3000, 'the call window');
    })
    .then(function () {
      check('it calls it by the key that names its Mac', asked()[0] === picked.key && /^@9f8e7d6c5b:/.test(asked()[0]), String(asked()[0]));
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      return until(wave, 5000, 'the sound wave in its box');
    })
    .then(function () {
      var at = wave().getBoundingClientRect();
      var box = q('.ca-sessinsp .ca-composer').getBoundingClientRect();
      check('the sound wave is whole in its box', at.width > 0 && at.left >= box.left && at.right <= box.right && at.bottom <= box.bottom + 1, JSON.stringify([at, box]));
      wave().click();
      return until(function () { return asked().length === 2; }, 3000, 'the call window from the box');
    })
    .then(function () {
      check('and so does the sound wave', asked()[1] === picked.key, String(asked()[1]));
    })
    .catch(function (e) { check('ran', false, String(e)); })
    .then(done);
})();
