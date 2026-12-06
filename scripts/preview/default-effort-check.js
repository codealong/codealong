// Checks Settings › Accounts' default effort controls and Open settings button
// (ui/AccountsSection.tsx): the Default effort card saves per-harness defaults into
// `[harnesses.<h>]`, each account card shows what Default resolves to, Edit sets a per-account
// override, and Open settings opens the account's native config file.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/default-effort-check.js
(function () {
  window.__keepConfig = true;
  var card = function (name) { return document.getElementById('ca-acct-' + name); };
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var rowFor = function (word) { return all('.ca-effort-row').filter(function (r) { return r.textContent.indexOf(word) >= 0; })[0]; };

  (async function () {
    try {
      await until(function () { return q('.ca-side-config'); }, 20000, 'no settings button');
      q('.ca-side-config').click();
      await until(function () { return button('Accounts', q('.ca-settings-nav')); }, 5000, 'Settings didn’t open');
      button('Accounts', q('.ca-settings-nav')).click();
      await until(function () { return q('.ca-effort-card') && card('claude') && card('codex'); }, 5000, 'Settings › Accounts didn’t load');

      check('Default effort card offers Claude Code and Codex', !!rowFor('Claude Code') && !!rowFor('Codex'));
      check('Claude card shows native default effort initially', card('claude').textContent.indexOf('Extra (account’s own)') >= 0, card('claude').textContent);
      check('Codex card shows native default effort initially', card('codex').textContent.indexOf('High (account’s own)') >= 0, card('codex').textContent);

      // Picking a harness default updates [harnesses.claude] via set_harness_effort (not save_config) and shows on the account card.
      button('High', rowFor('Claude Code')).click();
      await until(function () { return calls('set_harness_effort').length > 0; }, 3000, 'harness default didn’t save');
      var sentEffort = calls('set_harness_effort')[calls('set_harness_effort').length - 1][1];
      check('harness default saves via set_harness_effort', sentEffort && sentEffort.harness === 'claude' && sentEffort.effort === 'high' && calls('save_config').length === 0, JSON.stringify(sentEffort));
      await until(function () { return card('claude').textContent.indexOf('High (Claude Code default)') >= 0; }, 3000, 'Claude card didn’t reflect harness default');
      check('Claude card reflects harness default', true);

      // Open settings button exists and invokes open_account_settings.
      var openBtn = button('Open settings', card('claude'));
      check('Open settings button has path tooltip', !!openBtn && openBtn.title.indexOf('settings.json') >= 0, openBtn && openBtn.title);
      openBtn.click();
      await until(function () { return calls('open_account_settings').length > 0; }, 3000, 'Open settings didn’t fire');
      check('Open settings invokes open_account_settings for the account', calls('open_account_settings')[0][1].account === 'claude', JSON.stringify(calls('open_account_settings')));

      // Edit form shows inherited Default (High) and saves a per-account override.
      button('Edit', card('claude')).click();
      await until(function () { return q('.ca-acct-form'); }, 3000, 'Edit form didn’t open');
      check('Edit form Default button shows resolved harness default', !!button('Default (High)', q('.ca-acct-form')));
      button('Max', q('.ca-acct-form')).click();
      await until(function () { return button('Max', q('.ca-acct-form')).getAttribute('aria-checked') === 'true'; }, 2000, 'Max didn’t select');
      button('Save', q('.ca-acct-form')).click();
      await until(function () { return calls('save_accounts').length > 0; }, 3000, 'Save didn’t save accounts');
      var savedClaude = calls('save_accounts')[0][1].accounts.filter(function (a) { return a.name === 'claude'; })[0];
      check('per-account override saves effort on the account', savedClaude && savedClaude.effort === 'max', JSON.stringify(savedClaude));
    } catch (e) {
      check(String(e.message || e), false);
    }
    done();
  })();
})();
