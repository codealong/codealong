// Checks the command lines in the status bar (ui/StatusBar.tsx, cliVersions.ts): an account whose
// command line has a newer version out has an arrow on its chip, the others not (one up to date,
// one whose newest version couldn't be read); hovering it brings up its card over the chip, which
// says which is out, what's here and who else the update covers, and stays up while the pointer is
// on it; Update asks for it, says how it went in a toast and takes the mark off every account it
// covered, and one that fails says why and keeps its mark.
// @fixture-run: PREVIEW_USAGE=scripts/preview/usage-sample.json PREVIEW_CLI_VERSIONS=scripts/preview/cli-versions-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/cli-versions-check.js
(function () {
  var chipOf = function (account) {
    return all('.ca-statusbar-accts .ca-uchip').filter(function (c) { return (q('.ca-uchip-name', c) || {}).textContent === account; })[0];
  };
  var marked = function () {
    return all('.ca-statusbar-accts .ca-uchip').filter(function (c) { return q('.ca-uchip-update', c); }).map(function (c) { return q('.ca-uchip-name', c).textContent; }).join(',');
  };
  var card = function () { return q('.ca-usage-popover.has-buttons'); };
  var update = function () { return all('.ca-cli-update button').filter(function (b) { return b.textContent === 'Update'; })[0]; };
  var toast = function () { return (q('.ca-toast') || {}).textContent || ''; };
  // React hears the pointer coming onto an element, or off it, from mouseover and mouseout.
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var leave = function (el) { el.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body })); };

  until(marked, 20000)
    .then(function () {
      check('only accounts with a newer version out are marked', marked() === 'claude,claude-work,codex', marked());
      check('the chip says so to a screen reader', /\. Claude Code 2\.1\.354, 2\.1\.358 is out$/.test(chipOf('claude').getAttribute('aria-label')), chipOf('claude').getAttribute('aria-label'));
      enter(chipOf('claude'));
      return until(card, 3000);
    })
    .then(function () {
      check('its card says which is out', q('.ca-cli-update-title', card()).textContent === 'Claude Code 2.1.358 is out', q('.ca-cli-update-title', card()).textContent);
      check('and what’s here, and who else the update covers', /^You have 2\.1\.354\. The update covers claude-work too\./.test(q('.ca-cli-update-text', card()).textContent), q('.ca-cli-update-text', card()).textContent);
      check('and what it runs', q('.ca-cli-update-foot code', card()).textContent === 'claude update', q('.ca-cli-update-foot code', card()).textContent);
      var c = card().getBoundingClientRect();
      var at = chipOf('claude').getBoundingClientRect();
      check('it opens over the chip, inside the window', c.bottom <= at.top && c.top >= 0, JSON.stringify({ card: [c.top, c.bottom], chip: at.top }));
      leave(chipOf('claude'));
      enter(card());
      return wait(400);
    })
    .then(function () {
      check('the card stays while the pointer is on it', !!card());
      update().click();
      return until(function () { return toast().indexOf('Claude Code is updated to 2.1.358.') >= 0; }, 5000);
    })
    .then(function () {
      check('Update asks for it, puts the card away and says how it went', sent('update_cli').map(function (a) { return a.name; }).join() === 'claude' && !card(), JSON.stringify(sent('update_cli')));
      // The engine's next board, which it publishes as soon as it has read them again.
      return window.__TAURI_INTERNALS__.invoke('get_board').then(function (b) { window.__emit('board', b); });
    })
    .then(function () {
      return until(function () { return marked() === 'codex'; }, 5000);
    })
    .then(function () {
      check('and the mark comes off every account it covered', true);
      enter(chipOf('codex'));
      return until(card, 3000);
    })
    .then(function () {
      update().click();
      return until(function () { return /^Codex wasn't updated/.test(toast()); }, 5000);
    })
    .then(function () {
      check('one that fails says why, and keeps its mark', /already running/.test(toast()) && marked() === 'codex', toast());
      leave(chipOf('codex'));
    })
    .then(done)
    .catch(function (e) { stopped(e.message); });
})();
