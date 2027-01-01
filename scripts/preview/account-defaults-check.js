// Checks editable per-account defaults in the bottom status bar hover card (StatusBar.tsx,
// AccountDefaults.tsx) and mirrored in Settings › Accounts (AccountsSection.tsx): Bypass chip
// bolt cue, hovering opens the defaults card on any chip, direct save + Undo on mode/model/effort,
// pinned model dropdown across hover leave and Escape-first dismissal, Cursor desktop app
// read-only secondary mode, and Settings › deep link.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/account-defaults-check.js
(function () {
  var chipOf = function (account) {
    return all('.ca-statusbar-accts .ca-uchip').filter(function (c) { return (q('.ca-uchip-name', c) || {}).textContent === account; })[0];
  };
  var card = function () { return q('.ca-usage-popover.has-defaults'); };
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var leave = function (el) { el.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body })); };

  (async function () {
    try {
      await until(function () { return chipOf('claude') && chipOf('claude2') && chipOf('cursor'); }, 20000, 'status bar account chips');

      // Only accounts defaulting to Bypass/Skips show the red bolt on their chip.
      check('claude2 chip shows the bypass bolt while claude and codex do not', !!q('.ca-uchip-skips', chipOf('claude2')) && !q('.ca-uchip-skips', chipOf('claude')) && !q('.ca-uchip-skips', chipOf('codex')), 'bolts');

      // Hovering claude opens the defaults hover card with Mode, Model, Effort, Starts in.
      enter(chipOf('claude'));
      await until(card, 3000, 'claude defaults hover card');
      var rect = card().getBoundingClientRect();
      var chipRect = chipOf('claude').getBoundingClientRect();
      check('card opens cleanly above the chip inside the window', rect.bottom <= chipRect.top && rect.top >= 0 && rect.left >= 0 && rect.right <= window.innerWidth, JSON.stringify({ card: [rect.left, rect.top, rect.right, rect.bottom], chipTop: chipRect.top }));
      check('card renders Defaults controls for Mode, Model, Effort and Starts in', !!q('.ca-modeseg', card()) && !!q('.ca-defaults-model', card()) && !!q('.ca-effort', card()), card().textContent);
      var segOverflow = all('.ca-defaults .ca-segctl button', card()).some(function (b) { return b.getBoundingClientRect().right > rect.right + 0.5; });
      check('segmented controls stay inside the card with no right-edge clipping', !segOverflow);

      // Clicking Bypass saves directly, shows Saved + Undo, and puts the bolt on claude's chip.
      q('.ca-modeseg button[aria-label="Bypass"]', card()).click();
      await until(function () { return q('.ca-defaults-status.is-saved', card()); }, 3000, 'saved notice');
      check('switching mode sends set_account_default and shows saved file path', sent('set_account_default').some(function (a) { return a.account === 'claude' && a.change.field === 'mode' && a.change.value === 'bypassPermissions'; }) && /Saved to ~\/\.claude\/settings\.json/.test(q('.ca-defaults-status.is-saved', card()).textContent), q('.ca-defaults-status.is-saved', card()).textContent);
      check('claude chip immediately shows bypass bolt after switching to Bypass', !!q('.ca-uchip-skips', chipOf('claude')));

      // Clicking Undo reverts back to Auto and removes the bolt.
      q('.ca-defaults-status .ca-linkbtn', card()).click();
      await until(function () { return !q('.ca-uchip-skips', chipOf('claude')); }, 3000, 'bolt cleared by undo');
      check('Undo reverts mode back to auto', sent('set_account_default').slice(-1)[0].change.value === 'auto');

      // Opening the Model menu pins the card open across leave; Escape closes only the menu.
      q('.ca-defaults-model', card()).click();
      await until(function () { return q('.ca-defaults-menu'); }, 3000, 'model picker menu');
      var menu = q('.ca-defaults-menu');
      var menuRect = menu.getBoundingClientRect();
      var menuPos = getComputedStyle(menu).position;
      check('model picker portal is fixed and visible inside the viewport', menuPos === 'fixed' && menuRect.width >= 180 && menuRect.height >= 40 && menuRect.top >= 0 && menuRect.bottom <= window.innerHeight && menuRect.left >= 0 && menuRect.right <= window.innerWidth, JSON.stringify({ pos: menuPos, rect: [menuRect.left, menuRect.top, menuRect.right, menuRect.bottom], vh: window.innerHeight }));
      leave(card());
      enter(chipOf('claude2'));
      await wait(300);
      check('open model menu pins hover card against pointer leave and chip crossing', !!q('.ca-defaults-menu') && q('.ca-uchip-name', card()).textContent === 'claude');
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      await until(function () { return !q('.ca-defaults-menu'); }, 2000, 'model menu closed by Escape');
      check('first Escape closes only the model menu and leaves the card open', !!card());

      // Antigravity includes all 7 modes including Plan.
      leave(card());
      enter(chipOf('antigravity'));
      await until(function () { return card() && q('.ca-uchip-name', card()).textContent === 'antigravity'; }, 3000, 'antigravity card');
      var agyModes = all('.ca-modeseg button', card()).length;
      check('Antigravity offers all 7 default modes including Plan', agyModes === 7 && !!q('.ca-modeseg button[aria-label="Plan"]', card()), agyModes);

      // Cursor shows CLI mode plus read-only Cursor app secondary mode.
      leave(card());
      enter(chipOf('cursor'));
      await until(function () { return card() && q('.ca-uchip-name', card()).textContent === 'cursor'; }, 3000, 'cursor card');
      check('Cursor card shows read-only Cursor app secondary mode', /Cursor app:/.test((q('.ca-defaults-elsewhere', card()) || {}).textContent || '') && /Run Everything/.test(q('.ca-defaults-elsewhere', card()).textContent), card().textContent);

      // Settings › link opens Settings › Accounts with mirrored Default mode & Default model rows.
      var settingsBtn = all('.ca-defaults-foot button', card()).filter(function (b) { return /Settings/.test(b.textContent); })[0];
      settingsBtn.click();
      var cursorCard = await until(function () { return document.getElementById('ca-acct-cursor'); }, 5000, 'Settings › Accounts cursor card');
      check('Settings › opens Settings › Accounts showing Default mode, Default model, and Cursor app note', /Default mode/.test(cursorCard.textContent) && /Default model/.test(cursorCard.textContent) && /Run Everything/.test(cursorCard.textContent), cursorCard.textContent);
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
