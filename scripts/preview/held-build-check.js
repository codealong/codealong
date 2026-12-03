// Checks Hold new builds in Codealong Dev (src-tauri/src/held.rs, ui/Updates.tsx): once a relaunch
// kept a new build aside (pushed as held.rs `watch` would), the sidebar offers New build ready ·
// Switch ahead of Update, and a click asks the app to switch (`switch_build`). Settings › General
// has Hold new builds only in a development build, and ticking it saves `[updates] hold` with the
// update checks left as they were.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/held-build-check.js
(function () {
  var status = function (s) { window.__emit('update-status', (window.__update = Object.assign({ current: '0.6.0' }, s))); };
  var side = function () { return q('.ca-side-update'); };
  var behind = { built: '1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b', commits: 3, source: '/Users/me/projects/codealong', laneId: '/Users/me/projects/codealong', checkedAt: Date.now() };
  var held = { bundle: '/t/held/Codealong Dev.app', commit: '9f8e7d6c5b4a39281706f5e4d3c2b1a098765432', clean: true, script: '/Users/me/projects/codealong/scripts/relaunch.sh', heldAt: Date.now() };
  var hold = function () {
    return all('.ca-settings-pane .ca-field').filter(function (f) { var s = f.querySelector(':scope > span:not(.ca-checkbox)'); return s && s.textContent === 'Hold new builds'; })[0];
  };
  var saved = function () { var s = sent('save_config'); return s.length ? s[s.length - 1].config : null; };

  (async function () {
    try {
      await until(function () { return q('.ca-side'); }, 20000, 'the sidebar');
      status({ state: 'off', behind: behind });
      await until(function () { return side() && /^Update/.test(side().textContent.trim()); }, 3000, 'no Update in the sidebar');
      status({ state: 'off', behind: behind, held: held });
      await until(function () { return side() && /Switch/.test(side().textContent); }, 3000, 'no Switch in the sidebar');
      check('a build kept aside is offered ahead of Update', side().textContent.trim() === 'New build ready · Switch', side().textContent);
      check('naming the commit it was built from', /from 9f8e7d6c and kept it aside/.test(side().title), side().title);
      side().click();
      await until(function () { return calls('switch_build').length > 0; }, 3000, 'Switch asked nothing of the app');
      check('Switch asks the app to switch', calls('switch_build').length === 1, String(calls('switch_build').length));

      q('.ca-side-config').click();
      await until(hold, 20000, 'Hold new builds in General');
      var box = hold().querySelector('input[type=checkbox]');
      check('off until you hold them', !box.checked, hold().textContent);
      check('saying what Switch is for', /New build ready · Switch/.test(hold().textContent), hold().textContent);
      box.click();
      await until(function () { return saved() && saved().updates && saved().updates.hold === true; }, 5000, 'the setting saved');
      check('saves hold, keeping the update checks as they were', saved().updates.check === true, JSON.stringify(saved().updates));

      status({ state: 'upToDate', checkedAt: Date.now() });
      await until(function () { return !hold(); }, 3000, 'Hold new builds still shown in a release build');
      check('a release build, which waits for Restart to update already, has no Hold new builds', !hold(), '');
    } catch (e) {
      check(String(e.message || e), false);
    }
    done();
  })();
})();
