// Checks the box of a session on another of your machines that isn't running (useResume.ts): it
// has the place, model and mode a session here has, as that machine's account offers them but for
// its apps; its mode chip says the one it will go on in, not the one it last ran in; a pick asks
// nothing of the session, and the message that resumes it there carries it.
// @fixture-run: scripts/preview.sh peek '' scripts/preview/remote-resume-check.js
(function () {
  // This runs before the app's script: pick a Claude Code session in a terminal on this Mac whose
  // account offers modes, and show a copy of it as if it had ended on another.
  var read = function (url) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', url, false);
    xhr.send();
    return JSON.parse(xhr.responseText);
  };
  var board = read('./board.json');
  var accounts = read('./start-options.json').accounts;
  var account = function (s) { return accounts.filter(function (a) { return a.name === s.account && a.harness === s.harness; })[0]; };
  var withModes = function (a) { return a ? a.places.filter(function (p) { return p.modes && (a.resumes || []).indexOf(p.place) >= 0; }) : []; };
  var picked = null;
  var lane = null;
  board.lanes.forEach(function (l) {
    l.sessions.forEach(function (s) {
      if (!picked && s.harness === 'claude' && s.surface === 'cli' && !s.hosted && !s.hostApp && !s.archived && !s.helper && !s.bot && !l.hidden && !l.device && withModes(account(s)).some(function (p) { return p.place === 'terminal'; })) {
        picked = s;
        lane = l;
      }
    });
  });
  if (!picked) { stopped('no Claude Code session in a terminal on an account that offers modes'); return; }
  var terminal = withModes(account(picked)).filter(function (p) { return p.place === 'terminal'; })[0];
  // One that ran in a mode a terminal doesn't bring back.
  var ran = terminal.modes.offered.filter(function (m) { return terminal.modes.kept.indexOf(m.id) < 0 && m.id !== terminal.modes.otherwise; })[0];
  var goesOnIn = terminal.modes.offered.filter(function (m) { return m.id === terminal.modes.otherwise; })[0];

  var SHORT = 'b7c8d9e0f1';
  var key = '@' + SHORT + ':' + picked.key;
  var l = JSON.parse(JSON.stringify(lane));
  l.id = '@' + SHORT + ':' + lane.id;
  l.device = { name: 'Mac mini', short: SHORT, color: 'gray', online: true, lastSeen: null };
  l.targets = [];
  l.defaultTarget = null;
  var s = JSON.parse(JSON.stringify(picked));
  Object.assign(s, { key: key, openTarget: '', pid: null, live: false, status: 'idle', asks: false, mode: { kind: ran.kind, label: ran.label, detail: ran.detail } });
  delete s.modes;
  l.sessions = [s];
  window.__madeSessions = {};
  window.__madeSessions[key] = s;
  var first = JSON.parse(JSON.stringify(board));
  first.lanes.push(l);
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd !== 'get_board') return real.apply(this, arguments);
    window.__calls.push([cmd, args, options]);
    return Promise.resolve(JSON.parse(JSON.stringify(first)));
  };
  localStorage.setItem('codealong.preview.peek', key);
  localStorage.removeItem('codealong.draft.' + key);
  // It went on in a terminal there last; where this Mac's own went on is kept apart.
  var resumed = { };
  resumed[picked.account] = 'background';
  resumed['@' + SHORT + ':' + picked.account] = 'terminal';
  localStorage.setItem('codealong.resumed', JSON.stringify(resumed));

  var modeChip = function () { return q('.ca-peek .ca-composer-who .ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip'); };
  var placeChip = function () { return q('.ca-peek .ca-composer-who .ca-boxplace .ca-modemenu-chip'); };
  var said = function () { return modeChip() ? modeChip().textContent.trim() : ''; };
  var lines = function (menu) { return all('.ca-peek .ca-composer-who ' + menu + ' .ca-picker-opt'); };
  var titles = function (menu) { return lines(menu).map(function (o) { return q('.ca-picker-title', o).textContent.trim(); }); };
  var box = function () { return q('.ca-peek .ca-composer-field textarea'); };

  say('remote resume check: ' + key + ', which ran in ' + ran.label);
  until(function () { return !!modeChip() && !!placeChip(); }, 20000, 'no mode and place to pick for a session that isn’t running on another machine')
    .then(function () {
      var asked = sent('device_start_options');
      check('what it offers is asked of the machine it’s on', asked.length > 0 && asked.every(function (a) { return a.device === SHORT; }), JSON.stringify(asked));
      check('it says the mode it will go on in, not the one it ran in', said() === goesOnIn.label && said() !== ran.label, said());
      check('it goes on where its account last did there', placeChip().textContent.trim() === terminal.label, placeChip().textContent.trim());
      placeChip().click();
      return until(function () { return lines('.ca-boxplace').length > 0; }, 3000, 'no places');
    })
    .then(function () {
      var got = titles('.ca-boxplace');
      check('it offers none of that machine’s apps', got.length > 1 && !got.some(function (x) { return / app$/.test(x); }), got.join(', '));
      placeChip().click();
      modeChip().click();
      return until(function () { return lines('.ca-modemenu:not(.ca-boxplace)').length > 0; }, 3000, 'no modes');
    })
    .then(function () {
      var got = titles('.ca-modemenu:not(.ca-boxplace)');
      check('it lists the modes it can go on in there', got.join() === terminal.modes.offered.map(function (m) { return m.label; }).join(), got.join(', '));
      lines('.ca-modemenu:not(.ca-boxplace)')[0].click();
      return until(function () { return said() === terminal.modes.offered[0].label; }, 3000, 'the pick doesn’t show');
    })
    .then(function () {
      check('a pick asks nothing of the session', calls('switch_session_mode').length === 0 && calls('resume_session').length === 0, String(calls('resume_session').length));
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box(), 'Go on');
      box().dispatchEvent(new Event('input', { bubbles: true }));
      return wait(50);
    })
    .then(function () {
      box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
      return until(function () { return calls('resume_session').length === 1; }, 5000, 'the message resumed nothing');
    })
    .then(function () {
      var asked = sent('resume_session')[0];
      check('the message resumes it there, in the mode picked', asked.key === key && asked.prompt === 'Go on' && asked.resume.place === 'terminal' && asked.resume.mode === terminal.modes.offered[0].id, JSON.stringify(asked));
    })
    .then(done, stopped);
})();
