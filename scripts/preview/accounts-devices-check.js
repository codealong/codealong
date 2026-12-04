// Checks Settings › Accounts with your other Macs (ui/AccountDevices.tsx, deviceAccounts.ts): each
// card's Devices line says how the same subscription stands on each linked Mac, matched by who it's
// signed in as (the made-up Mac's claude is sam@home.example, as the Mac mini's claude-home is) and
// else by name (Antigravity says no one), the one signed in as the same person first; one whose
// usage can't say it's signed in says only that it's there; a Mac that has none says Not added;
// and the accounts only
// the other Macs have are listed once, with the Macs that have them, and Add here opens the new
// account's form by that name. The accounts and the other Macs are made up here; who this Mac's are
// signed in as is the made-up Mac's usage (fixture.rs `usage`).
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/accounts-devices-check.js
(function () {
  var info = function (name, harness, home, over) {
    return Object.assign({ name: name, harness: harness, home: home, command: null, start: null, acp: null, monthly: null, per_token: false, disabled: false, folderExists: true, signedIn: true, email: null, signInNote: null }, over);
  };
  var accounts = [
    info('claude', 'claude', '~/.claude', { command: 'claude', email: 'sam@home.example' }),
    info('claude2', 'claude', '~/.claude2', { command: 'claude2', email: 'sam@northwind.example' }),
    info('codex', 'codex', '~/.codex', { command: 'codex' }),
    info('antigravity', 'antigravity', '~/.gemini/antigravity', { command: '' }),
  ];
  var who = function (org) { return { email: 'sam@' + org + '.example', organization: 'org-' + org }; };
  var used = function (account, harness, over) {
    return Object.assign({ account: account, harness: harness, plan: null, meters: [], asOf: Date.now(), error: null, needsSignIn: false, loading: false }, over);
  };
  var mac = function (key, name, color, online, usage) {
    return { key: key, short: key, name: name, color: color, online: online, via: online ? 'iroh' : null, since: null, lastSeen: online ? null : Date.now() - 3600000, remoteControl: false, app: '0.41.0', linkedBack: true, loading: false, usage: usage, kind: 'mac' };
  };
  var view = {
    enabled: true,
    me: { key: 'f0e1d2c3b4', short: 'f0e1d2c3b4', name: 'MacBook Pro', tailscale: 'off', tailnet: null, address: null, iroh: 'online', remoteControl: false, error: null },
    devices: [
      mac('9f8e7d6c5b', 'Mac mini', 'teal', true, [
        used('claude-home', 'claude', { plan: 'Max 20x', signedInAs: who('home') }),
        used('claude2', 'claude', { plan: 'Team', needsSignIn: true, signedInAs: who('northwind') }),
        used('codex-work', 'codex', { plan: 'Business', signedInAs: who('northwind') }),
      ]),
      mac('4a3b2c1d0e', 'Studio', 'purple', false, [
        used('claude', 'claude', { signedInAs: who('home') }),
        used('antigravity', 'antigravity'),
        used('codex-work', 'codex', { signedInAs: who('northwind') }),
      ]),
    ],
    phones: [mac('7c6b5a4d3e', 'Sam’s iPhone', 'blue', true, [])].map(function (p) { return Object.assign(p, { kind: 'phone' }); }),
    found: [],
    asks: [],
    lanes: [],
    prSessions: {},
  };
  mockInvoke({
    get_accounts: function () { return JSON.parse(JSON.stringify(accounts)); },
    found_accounts: [],
    chrome_profiles: [],
    devices: function () { return JSON.parse(JSON.stringify(view)); },
  });
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var card = function (name) { return document.getElementById('ca-acct-' + name); };
  var macs = function (name) {
    return all('.ca-acct-mac', card(name)).map(function (m) { return m.querySelector('.ca-devbadge').textContent.trim() + ': ' + m.querySelector('.ca-acct-mac-state').textContent.trim(); });
  };
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };

  (async function () {
    try {
      await until(function () { return q('.ca-side-config'); }, 20000, 'no Settings button');
      q('.ca-side-config').click();
      await until(function () { return nav('Accounts'); }, 3000, 'no Accounts in Settings');
      nav('Accounts').click();
      await until(function () { return card('claude') && macs('claude').length > 0; }, 5000, 'no Devices line on claude’s card');
      // Who this Mac's accounts are signed in as comes with the board's usage, which can come
      // after the other Macs do: its plan on the card says it's here.
      await until(function () { var plan = card('claude').querySelector('.ca-ucard-plan'); return plan && /Max 20x/.test(plan.textContent); }, 5000, 'no usage on claude’s card');

      check('the same sign-in under another name, and the same under the same', macs('claude').join(' | ') === 'Mac mini: Signed in, as claude-home | Studio: Signed in', macs('claude').join(' | '));
      check('one that wants signing in there says so, and a Mac without it says Not added', macs('claude2').join(' | ') === 'Mac mini: Not signed in | Studio: Not added', macs('claude2').join(' | '));
      check('another person’s account by another name isn’t this one', macs('codex').join(' | ') === 'Mac mini: Not added | Studio: Not added', macs('codex').join(' | '));
      check('one that says no one goes by its name, and one that can’t say it’s signed in says only that it’s there', macs('antigravity').join(' | ') === 'Mac mini: Not added | Studio: Added', macs('antigravity').join(' | '));
      check('a phone keeps no accounts', !all('.ca-acct-mac .ca-devbadge').some(function (b) { return /iPhone/.test(b.textContent); }));
      var attn = all('.ca-acct-mac-state.is-attn', card('claude2')).map(function (s) { return s.textContent.trim(); });
      check('Not signed in is marked as wanting you', attn.join() === 'Not signed in', attn.join());

      var rows = all('.ca-found-row').filter(function (r) { return button('Add here', r); });
      var listed = rows.map(function (r) { return r.querySelector('.ca-ucard-name').textContent + ' on ' + all('.ca-devbadge', r).map(function (b) { return b.textContent.trim(); }).join(', '); });
      check('the accounts only your other Macs have, each once with the Macs that have it', listed.join(' | ') === 'codex-work on Mac mini, Studio', listed.join(' | '));
      var note = rows[0] ? rows[0].querySelector('.ca-found-note').textContent : '';
      check('saying who it’s signed in as, and that this Mac signs in separately', /^Signed in as sam@northwind\.example\. This Mac signs in to it separately\.$/.test(note), note);

      button('Add here', rows[0]).click();
      await until(function () { return q('.ca-settings input[value="codex-work"]'); }, 3000, 'Add here opened no form named codex-work');
      var folder = all('.ca-field input').map(function (i) { return i.value; });
      check('Add here opens a Codex account’s form by that name, with its own folder', folder.indexOf('~/.codex-work') >= 0, folder.join(' | '));
      check('it saves nothing by itself', calls('save_accounts').length === 0);
    } catch (e) {
      check(String(e.message || e), false);
    }
    done();
  })();
})();
