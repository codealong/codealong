// Checks Chrome status, setup actions, and browser profile editing in Settings › Accounts
// (ui/AccountsSection.tsx): Claude, Antigravity, and Codex show Chrome readiness badges/rows and
// one-click setup actions; accounts that make pages or track Chrome offer Browser profile in Edit,
// while harnesses without either (OpenCode) do not.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/accounts-chrome-check.js
(function () {
  var info = function (name, harness, home, over) {
    return Object.assign({ name: name, harness: harness, home: home, command: null, start: null, acp: null, monthly: null, per_token: false, disabled: false, makesPages: false, folderExists: true, signedIn: true, email: null, signInNote: null }, over);
  };
  var accounts = [
    info('claude', 'claude', '~/.claude', {
      command: 'claude',
      email: 'ana@example.com',
      makesPages: true,
      chromeStatus: { state: 'ready', label: 'Chrome ready', detail: 'Paired with Chrome’s Personal profile.' },
    }),
    info('claude2', 'claude', '~/.claude2', {
      command: 'claude2',
      email: 'ana@work.example',
      makesPages: true,
      chromeStatus: { state: 'needsSetup', label: 'Extension not installed', detail: 'Claude in Chrome isn’t installed in Chrome’s Work profile.', setup: 'installExtension', setupLabel: 'Install extension' },
    }),
    info('antigravity', 'antigravity', '~/.gemini/antigravity', {
      command: 'agy',
      chromeStatus: { state: 'needsSetup', label: 'Remote debugging off', detail: 'Turn on remote debugging in Chrome (chrome://inspect/#remote-debugging) so Antigravity can attach to your Chrome tabs.', setup: 'enableRemoteDebugging', setupLabel: 'Enable in Chrome' },
    }),
    info('codex', 'codex', '~/.codex', {
      command: 'codex',
      chromeStatus: { state: 'notConfigured', label: 'Chrome not set up', detail: 'Add Chrome DevTools MCP to config.toml to let Codex drive your Chrome tabs.', setup: 'addChromeMcp', setupLabel: 'Set up Chrome' },
    }),
    info('opencode', 'opencode', '~/.local/share/opencode', { command: 'opencode' }),
  ];
  var profiles = [
    { id: 'Personal', name: 'Personal', dir: 'Default', email: 'ana@example.com', browser: 'chrome' },
    { id: 'Work', name: 'Work', dir: 'Profile 3', email: 'ana@work.example', browser: 'chrome' },
    { id: 'aside:Work', name: 'Work', dir: 'Default', email: 'ana@work.example', browser: 'aside' },
  ];
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'get_accounts') return Promise.resolve(JSON.parse(JSON.stringify(accounts)));
    if (cmd === 'found_accounts') return Promise.resolve([]);
    if (cmd === 'chrome_profiles') return Promise.resolve(JSON.parse(JSON.stringify(profiles)));
    if (cmd === 'setup_chrome') {
      window.__calls.push([cmd, args]);
      accounts = accounts.map(function (a) {
        if (a.name !== args.name) return a;
        return Object.assign({}, a, { chromeStatus: { state: 'needsSetup', label: 'Remote debugging off', detail: 'Turn on remote debugging in Chrome.', setup: 'enableRemoteDebugging', setupLabel: 'Enable in Chrome' } });
      });
      return Promise.resolve('Added chrome-devtools MCP to ~/.codex/config.toml and opened chrome://inspect/#remote-debugging in Chrome.');
    }
    // What's saved is what's read back, as config.toml would have it.
    if (cmd === 'save_accounts') {
      accounts = args.accounts.map(function (a) { return Object.assign({}, accounts.filter(function (b) { return b.name === a.name; })[0], a); });
    }
    return real(cmd, args, options);
  };
  var card = function (name) { return document.getElementById('ca-acct-' + name); };
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var field = function (label) { return all('.ca-acct-form .ca-field').filter(function (f) { var s = f.querySelector(':scope > span'); return s && s.textContent.trim() === label; })[0]; };
  var kv = function (name, label) {
    var dts = all('.ca-kv dt', card(name));
    var at = dts.filter(function (d) { return d.textContent.trim() === label; })[0];
    return at ? at.nextElementSibling.textContent.trim() : null;
  };
  var tagsOf = function (name) { return all('.ca-acct-tags .ca-tag', card(name)).map(function (el) { return el.textContent.trim(); }); };

  (async function () {
    try {
      await until(function () { return q('.ca-side-config'); }, 20000, 'no settings button');
      q('.ca-side-config').click();
      await until(function () { return button('Accounts', q('.ca-settings-nav')); }, 5000, 'Settings didn’t open');
      button('Accounts', q('.ca-settings-nav')).click();
      await until(function () { return card('opencode'); }, 5000, 'Settings › Accounts listed no accounts');
      check('an account with none set says nothing of pages', kv('claude2', 'Pages open in') === null);
      check('ready Claude card shows Chrome ready badge and detail row', tagsOf('claude').indexOf('Chrome ready') >= 0 && kv('claude', 'Chrome') === 'Paired with Chrome’s Personal profile.', tagsOf('claude').join(' | '));
      check('Antigravity card shows Remote debugging off badge and Enable in Chrome button', tagsOf('antigravity').indexOf('Remote debugging off') >= 0 && !!button('Enable in Chrome', card('antigravity')));
      check('unconfigured Codex card keeps header quiet and offers Set up Chrome', tagsOf('codex').indexOf('Chrome not set up') < 0 && !!button('Set up Chrome', card('codex')));

      // Clicking Set up Chrome on Codex invokes setup_chrome and shows its next-step note.
      button('Set up Chrome', card('codex')).click();
      await until(function () { return calls('setup_chrome').length > 0; }, 3000, 'Set up Chrome sent no command');
      check('Set up Chrome sends addChromeMcp for codex', calls('setup_chrome')[0][1].name === 'codex' && calls('setup_chrome')[0][1].kind === 'addChromeMcp', JSON.stringify(calls('setup_chrome')[0][1]));
      await until(function () { return card('codex').textContent.indexOf('Added chrome-devtools MCP') >= 0; }, 3000, 'setup note didn’t appear');
      check('Codex card reloads with updated Chrome status after setup', tagsOf('codex').indexOf('Remote debugging off') >= 0, tagsOf('codex').join(' | '));

      button('Edit', card('opencode')).click();
      await until(function () { return q('.ca-acct-form'); }, 3000, 'Edit showed no form');
      check('an account without page or Chrome support isn’t offered a profile', !field('Browser profile') && !field('Chrome profile'));
      button('Cancel', q('.ca-acct-form')).click();

      await until(function () { return card('codex') && button('Edit', card('codex')); }, 3000, 'the form didn’t close');
      button('Edit', card('codex')).click();
      await until(function () { return field('Chrome profile'); }, 3000, 'Codex wasn’t offered a Chrome profile');
      var codexOptions = all('option', field('Chrome profile').querySelector('select')).map(function (o) { return o.textContent; });
      check('Chrome-only accounts omit Aside profiles', codexOptions.join(' | ').indexOf('Aside') < 0 && codexOptions.length === 3, codexOptions.join(' | '));
      button('Cancel', q('.ca-acct-form')).click();

      await until(function () { return card('claude2') && button('Edit', card('claude2')); }, 3000, 'the form didn’t close');
      button('Edit', card('claude2')).click();
      await until(function () { return field('Browser profile'); }, 3000, 'an account that makes pages wasn’t offered a profile');
      var select = field('Browser profile').querySelector('select');
      var options = all('option', select).map(function (o) { return o.textContent; });
      check('it lists none, then Chrome and Aside profiles for Claude', options.join(' | ').indexOf('Personal · ana@example.com') >= 0 && options.join(' | ').indexOf('Work · ana@work.example') >= 0, options.join(' | '));
      var setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
      setter.call(select, 'Work');
      select.dispatchEvent(new Event('change', { bubbles: true }));
      await wait(100);
      button('Save', q('.ca-acct-form')).click();
      await until(function () { return calls('save_accounts').length > 0; }, 3000, 'Save saved nothing');
      var saved = calls('save_accounts')[0][1].accounts;
      var written = saved.map(function (a) { return a.name + '=' + a.chrome_profile; }).join(',');
      check('saving writes its profile and leaves the others as they were', written === 'claude=null,claude2=Work,antigravity=null,codex=null,opencode=null', written);
      await until(function () { return kv('claude2', 'Pages open in'); }, 3000, 'the card didn’t say where its pages open');
      check('its card says where its pages open', kv('claude2', 'Pages open in') === 'Chrome’s Work profile', kv('claude2', 'Pages open in'));
    } catch (e) {
      check(String(e.message || e), false);
    }
    done();
  })();
})();
