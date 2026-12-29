// Checks multi-check account privacy (AccountPrivacy.tsx, StatusBar.tsx, BoundariesPane.tsx):
// status bar hover card lists failing local checks with boundary note and runs `fix_privacy`;
// Settings › Accounts shows the Privacy checks card, switches level via `set_privacy_level`
// (showing the Claude tradeoff notice at `no-telemetry`), renders per-account check lists with
// optional checks, and offers bulk fix; Settings › Boundaries saves a per-boundary privacy override.
// @fixture-run: PREVIEW_TRAINING=scripts/preview/privacy-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/account-privacy-check.js
(function () {
  window.__keepConfig = true;
  var chipOf = function (account) {
    return all('.ca-statusbar-accts .ca-uchip').filter(function (c) { return (q('.ca-uchip-name', c) || {}).textContent === account; })[0];
  };
  var card = function () { return q('.ca-usage-popover.is-training'); };
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var toast = function () { return (q('.ca-toast') || {}).textContent || ''; };
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var pick = function (select, value) {
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(select, value);
    select.dispatchEvent(new Event('change', { bubbles: true }));
  };

  (async function () {
    try {
      await until(function () { return q('.ca-statusbar-accts .ca-uchip.is-training'); }, 20000, 'flagged privacy chip');
      var flagged = all('.ca-statusbar-accts .ca-uchip.is-training .ca-uchip-name').map(function (n) { return n.textContent; });
      check('flags only accounts failing required checks', flagged.join(',') === 'claude,cursor', flagged.join(','));

      enter(chipOf('claude'));
      await until(card, 3000, 'privacy hover popover');
      check('hover popover titles multi-check failure', q('.ca-training-title', card()).textContent === '2 privacy settings are on', q('.ca-training-title', card()).textContent);
      check('lists each failing check and boundary override', all('.ca-training-list li', card()).length === 2 && /Private level from work boundary/.test(card().textContent), card().textContent);
      button('Fix privacy settings', card()).click();
      await until(function () { return !card(); }, 3000, 'popover closed after fix');
      check('Fix privacy settings invokes fix_privacy', sent('fix_privacy').some(function (a) { return a.name === 'claude'; }), JSON.stringify(sent('fix_privacy')));
      await until(function () { return /Restart running sessions/.test(toast()); }, 3000, 'restart hint toast');
      check('toast hints to restart running sessions', /Privacy settings applied for claude/.test(toast()), toast());

      // Open Settings › Accounts.
      q('.ca-side-config').click();
      (await until(function () { return button('Accounts', q('.ca-settings-nav')); }, 5000, 'Accounts nav')).click();
      var privacyCard = await until(function () { return q('.ca-privacy-card'); }, 5000, 'Privacy checks card');
      check('Privacy checks card shows bulk fix for failing accounts', /2 accounts fall short/.test(privacyCard.textContent) && !!button('Fix 2 accounts', privacyCard), privacyCard.textContent);

      // Switch global level to No telemetry and verify tradeoff warning appears.
      button('No telemetry', privacyCard).click();
      await until(function () { return sent('set_privacy_level').some(function (a) { return a.level === 'no-telemetry'; }); }, 3000, 'set_privacy_level sent');
      await until(function () { return !!q('.ca-privacy-tradeoff', privacyCard); }, 3000, 'tradeoff warning');
      check('No telemetry shows Claude Remote Control tradeoff', /Remote Control/.test(q('.ca-privacy-tradeoff', privacyCard).textContent), q('.ca-privacy-tradeoff', privacyCard).textContent);

      // Per-account Privacy breakdown on Claude, Codex, OpenCode.
      var claudeCard = await until(function () { return document.getElementById('ca-acct-claude'); }, 5000, 'claude account card');
      check('Claude card shows boundary level and optional telemetry note', /Level: Private \(from work boundary\)/.test(claudeCard.textContent) && /Usage telemetry \(optional\)/.test(claudeCard.textContent), claudeCard.textContent);
      var opencodeCard = document.getElementById('ca-acct-opencode');
      check('OpenCode card tags Local privacy ok', opencodeCard && /Local privacy ok/.test(opencodeCard.textContent), opencodeCard && opencodeCard.textContent);

      // Switch to Settings › Boundaries and verify per-boundary privacy override persists.
      button('Boundaries', q('.ca-settings-nav')).click();
      (await until(function () { return button('Add boundary'); }, 5000, 'Add boundary button')).click();
      var modal = await until(function () { return q('.ca-routingdlg'); }, 5000, 'boundary modal');
      type(q('input[placeholder="authorized"]', modal), 'strict-work');
      all('input[type="checkbox"]', modal)[0].click();
      var selects = all('select', modal);
      pick(selects[2], 'strict');
      var saves = calls('save_config').length;
      button('Add boundary', modal).click();
      await until(function () { return calls('save_config').length > saves; }, 5000, 'boundary saved');
      var bCard = await until(function () {
        return all('.ca-settings-pane .ca-ucard').filter(function (c) { var n = c.querySelector('.ca-ucard-name'); return n && n.textContent.trim() === 'strict-work'; })[0];
      }, 5000, 'strict-work boundary card');
      check('boundary card renders Strict privacy override', /Privacy/.test(bCard.textContent) && /Strict/.test(bCard.textContent), bCard.textContent);
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
