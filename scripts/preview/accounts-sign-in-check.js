// Checks signing an account in on another Mac from Settings › Accounts (ui/AccountDevices.tsx,
// ui/SignInElsewhere.tsx): a Mac where the account wants signing in offers Sign in… when it's
// there and lets its linked devices act on it, and says why not otherwise; the dialog asks that
// Mac to start the sign-in, gives its page and a box for the code the page gives, hands the code
// back, and says once it's signed in; and a Codex account's sign-in shows the one-time code to
// enter on the page, with no box. The accounts, the other Macs and their answers are made up here;
// who this Mac's accounts are signed in as is the made-up Mac's usage (fixture.rs `usage`).
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/accounts-sign-in-check.js
(function () {
  var info = function (name, harness, home, over) {
    return Object.assign({ name: name, harness: harness, home: home, command: null, start: null, acp: null, monthly: null, per_token: false, disabled: false, folderExists: true, signedIn: true, email: null, signInNote: null }, over);
  };
  var accounts = [info('claude2', 'claude', '~/.claude2', { command: 'claude2' }), info('codex', 'codex', '~/.codex', { command: 'codex' })];
  var who = function (org) { return { email: 'sam@' + org + '.example', organization: 'org-' + org }; };
  var used = function (account, harness, over) {
    return Object.assign({ account: account, harness: harness, plan: null, meters: [], asOf: Date.now(), error: null, needsSignIn: false, loading: false }, over);
  };
  var mac = function (key, name, color, online, remoteControl, usage) {
    return { key: key, short: key, name: name, color: color, online: online, via: online ? 'iroh' : null, since: null, lastSeen: online ? null : Date.now() - 3600000, remoteControl: remoteControl, app: '0.41.0', linkedBack: true, loading: false, usage: usage, kind: 'mac' };
  };
  var view = {
    enabled: true,
    me: { key: 'f0e1d2c3b4', short: 'f0e1d2c3b4', name: 'MacBook Pro', tailscale: 'off', tailnet: null, address: null, iroh: 'online', remoteControl: false, error: null },
    devices: [
      mac('9f8e7d6c5b', 'Mac mini', 'teal', true, true, [used('claude2', 'claude', { needsSignIn: true, signedInAs: who('northwind') }), used('codex', 'codex', { needsSignIn: true, signedInAs: who('home') })]),
      mac('4a3b2c1d0e', 'Studio', 'purple', true, false, [used('claude2', 'claude', { needsSignIn: true, signedInAs: who('northwind') })]),
    ],
    phones: [],
    found: [],
    asks: [],
    lanes: [],
    prSessions: {},
  };
  var run = function (over) { return Object.assign({ id: 's1', account: 'claude2', state: 'waiting', url: 'https://claude.ai/oauth/authorize?z-abc', paste: true }, over); };
  mockInvoke({
    get_accounts: function () { return JSON.parse(JSON.stringify(accounts)); },
    found_accounts: [],
    chrome_profiles: [],
    devices: function () { return JSON.parse(JSON.stringify(view)); },
    device_sign_in: function (args) {
      return args.account === 'codex' ? run({ id: 's2', account: 'codex', url: 'https://auth.openai.com/codex/device', code: 'JB0K-TOE3M', paste: false }) : run();
    },
    device_sign_in_state: function (args) { return args.id === 's2' ? run({ id: 's2', account: 'codex', url: 'https://auth.openai.com/codex/device', code: 'JB0K-TOE3M', paste: false }) : run(); },
    device_sign_in_code: function () { return run({ state: 'done' }); },
    device_sign_in_cancel: null,
    open_url: null,
  });
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var card = function (name) { return document.getElementById('ca-acct-' + name); };
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var signIns = function (name) {
    return all('.ca-acct-mac', card(name)).map(function (m) {
      var b = button('Sign in…', m);
      return m.querySelector('.ca-devbadge').textContent.trim() + ': ' + (b ? (b.disabled ? 'off' : 'on') : 'none');
    });
  };
  var dialog = function () { return q('.ca-signin'); };

  (async function () {
    try {
      await until(function () { return q('.ca-side-config'); }, 20000, 'no Settings button');
      q('.ca-side-config').click();
      await until(function () { return nav('Accounts'); }, 3000, 'no Accounts in Settings');
      nav('Accounts').click();
      await until(function () { return card('claude2') && card('claude2').querySelector('.ca-acct-mac'); }, 5000, 'no Devices line on claude2’s card');
      await until(function () { return signIns('claude2').length === 2; }, 5000, 'claude2 isn’t on both Macs');

      check('offered on a Mac that lets its linked devices act, and not on one that doesn’t', signIns('claude2').join(' | ') === 'Mac mini: on | Studio: off', signIns('claude2').join(' | '));
      var off = button('Sign in…', all('.ca-acct-mac', card('claude2'))[1]);
      check('saying why not', /Let my linked devices act on sessions here/.test(off.title), off.title);

      button('Sign in…', all('.ca-acct-mac', card('claude2'))[0]).click();
      await until(function () { return dialog() && button('Open the sign-in page', dialog()); }, 3000, 'no sign-in page in the dialog');
      check('asks that Mac to sign that account in', JSON.stringify(calls('device_sign_in').map(function (c) { return c[1]; })) === JSON.stringify([{ device: '9f8e7d6c5b', account: 'claude2' }]), JSON.stringify(calls('device_sign_in')));
      check('titled for the account and the Mac', /Sign in claude2 on Mac mini/.test(dialog().textContent), dialog().querySelector('h2').textContent);
      button('Open the sign-in page', dialog()).click();
      await until(function () { return calls('open_url').length > 0; }, 2000, 'the page didn’t open');
      check('opens the page here', calls('open_url')[0][1].url === 'https://claude.ai/oauth/authorize?z-abc', JSON.stringify(calls('open_url')[0][1]));

      var box = dialog().querySelector('input');
      var set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
      set.call(box, 'abc#def');
      box.dispatchEvent(new Event('input', { bubbles: true }));
      await until(function () { return !button('Sign in', dialog()).disabled; }, 2000, 'Sign in stayed off with a code in the box');
      button('Sign in', dialog()).click();
      await until(function () { return /claude2 is signed in on Mac mini/.test(dialog().textContent); }, 3000, 'the dialog didn’t say it’s signed in');
      check('hands the code back to that Mac', calls('device_sign_in_code').length === 1 && calls('device_sign_in_code')[0][1].code === 'abc#def', JSON.stringify(calls('device_sign_in_code')));
      button('Done', dialog()).click();
      await until(function () { return !dialog(); }, 2000, 'Done left the dialog open');
      check('one that’s done isn’t stopped', calls('device_sign_in_cancel').length === 0);

      button('Sign in…', all('.ca-acct-mac', card('codex'))[0]).click();
      await until(function () { return dialog() && dialog().querySelector('.ca-signin-code'); }, 3000, 'no code in the Codex dialog');
      check('a Codex sign-in shows the code to enter, with no box', dialog().querySelector('.ca-signin-code').textContent === 'JB0K-TOE3M' && !dialog().querySelector('input'));
      button('Cancel', dialog()).click();
      await until(function () { return calls('device_sign_in_cancel').length > 0; }, 2000, 'closing it didn’t stop the sign-in');
      check('closing one before it’s done stops it there', calls('device_sign_in_cancel')[0][1].id === 's2', JSON.stringify(calls('device_sign_in_cancel')));
    } catch (e) {
      check(String(e.message || e), false);
    }
    done();
  })();
})();
