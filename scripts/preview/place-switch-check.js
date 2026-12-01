// Checks switching where a running or Codealong-hosted session runs from its box's place chip
// (SessionAgent.tsx `BoxPlace`, switchPlace.ts) and its menu (`Run in`), in both directions:
// Codealong -> terminal, terminal -> Codealong, and disabled while mid-turn.
// @fixture-run: scripts/preview.sh peek '' scripts/preview/place-switch-check.js
(function () {
  var read = function (url) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', url, false);
    xhr.send();
    return JSON.parse(xhr.responseText);
  };
  var board = read('./board.json');
  var accounts = read('./start-options.json').accounts;
  var account = function (s) { return accounts.filter(function (a) { return a.name === s.account && a.harness === s.harness; })[0]; };
  var picked = null;
  board.lanes.forEach(function (l) {
    l.sessions.forEach(function (s) {
      var a = account(s);
      if (!picked && !s.archived && s.surface === 'cli' && !l.hidden && !l.device && a && (a.resumes || []).indexOf('codealong') >= 0 && (a.resumes || []).indexOf('terminal') >= 0) {
        picked = s;
      }
    });
  });
  if (!picked) { stopped('no CLI session on an account that resumes in Codealong and a terminal'); return; }
  var acct = account(picked);
  var offered = acct.places.filter(function (p) { return acct.resumes.indexOf(p.place) >= 0; });
  var labelOf = function (place) { return (offered.filter(function (p) { return p.place === place; })[0] || {}).label; };
  var withSession = function (change) {
    var b = JSON.parse(JSON.stringify(board));
    b.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === picked.key) change(s); }); });
    return b;
  };

  localStorage.setItem('codealong.preview.peek', picked.key);
  localStorage.removeItem('codealong.draft.' + picked.key);

  var placeChip = function () { return q('.ca-peek .ca-composer-who .ca-boxplace .ca-modemenu-chip'); };
  var placeMenu = function () { return q('.ca-peek .ca-composer-who .ca-boxplace .ca-picker'); };
  var placeLines = function () { return placeMenu() ? all('.ca-picker-opt', placeMenu()) : []; };
  var lineTitle = function (o) { return q('.ca-picker-title', o).textContent.trim(); };
  var note = function () { var n = q('.ca-peek .ca-composer-note'); return n ? n.textContent : ''; };

  say('place switch check: ' + picked.key + ' on ' + acct.name);
  until(function () { return !!q('.ca-peek .ca-composer-field'); }, 20000, 'no box')
    .then(function () {
      // 1. Hosted in Codealong (Asks you, between turns): moves immediately to terminal.
      window.__emit('board', withSession(function (s) { s.hosted = true; s.live = true; s.status = 'needs'; s.asks = true; delete s.need; s.pid = null; }));
      return until(function () { return !!placeChip() && placeChip().textContent.trim() === 'Codealong'; }, 5000, 'no Codealong place chip');
    })
    .then(function () {
      check('hosted chip says Switch where it runs', /Switch where it runs/.test(placeChip().title), placeChip().title);
      placeChip().click();
      return until(function () { return placeLines().length > 0; }, 3000, 'place menu did not open');
    })
    .then(function () {
      check('offers every resumable place', placeLines().map(lineTitle).join(', ') === offered.map(function (p) { return p.label; }).join(', '), placeLines().map(lineTitle).join(', '));
      var termOpt = placeLines().filter(function (o) { return lineTitle(o) === labelOf('terminal'); })[0];
      check('terminal option is enabled on an Asks-you hosted session', !!termOpt && !termOpt.disabled, termOpt ? String(termOpt.disabled) : 'missing');
      termOpt.click();
      return until(function () { return calls('switch_session_place').length === 1 && /Moved/.test(note()); }, 5000, 'switch_session_place not answered');
    })
    .then(function () {
      var asked = sent('switch_session_place')[0];
      check('Codealong -> terminal calls switch_session_place with terminal', asked.key === picked.key && asked.place === 'terminal', JSON.stringify(asked));
      check('composer note shows result', /Moved/.test(note()), note());
      return menuOf(q('.ca-peek .ca-reply'));
    })
    .then(function (labels) {
      var runIn = labels.filter(function (l) { return l.indexOf('Run in › ') === 0; }).map(function (l) { return l.slice('Run in › '.length); });
      check('menu has Run in with the other places (excluding Codealong)', runIn.indexOf('Codealong') < 0 && runIn.indexOf(labelOf('terminal')) >= 0, labels.join(' | '));
      // 2. Hosted mid-turn: other places are disabled.
      window.__emit('board', withSession(function (s) { s.hosted = true; s.live = true; s.status = 'working'; s.asks = false; s.pid = null; }));
      return until(function () { return !!placeChip() && /once its turn ends/.test(placeChip().title); }, 3000, 'busy title missing');
    })
    .then(function () {
      placeChip().click();
      return until(function () { return placeLines().length > 0; }, 3000, 'busy menu did not open');
    })
    .then(function () {
      var termOpt = placeLines().filter(function (o) { return lineTitle(o) === labelOf('terminal'); })[0];
      check('other places are disabled mid-turn', !!termOpt && termOpt.disabled, termOpt ? String(termOpt.disabled) : 'missing');
      placeChip().click();
      return until(function () { return !placeMenu(); }, 3000, 'menu stayed open');
    })
    .then(function () {
      // 3. Running in a terminal -> moves into Codealong.
      window.__emit('board', withSession(function (s) { s.hosted = false; s.live = true; s.status = 'idle'; s.asks = false; s.pid = 4242; }));
      return until(function () { return !!placeChip() && placeChip().textContent.trim() !== 'Codealong'; }, 5000, 'no terminal place chip');
    })
    .then(function () {
      placeChip().click();
      return until(function () { return placeLines().length > 0; }, 3000, 'terminal place menu did not open');
    })
    .then(function () {
      var caOpt = placeLines().filter(function (o) { return lineTitle(o) === 'Codealong'; })[0];
      check('Codealong option is enabled on an idle terminal session', !!caOpt && !caOpt.disabled, caOpt ? String(caOpt.disabled) : 'missing');
      caOpt.click();
      return until(function () { return calls('switch_session_place').length === 2; }, 5000, 'terminal -> Codealong not called');
    })
    .then(function () {
      var asked = sent('switch_session_place')[1];
      check('terminal -> Codealong calls switch_session_place with codealong', asked.key === picked.key && asked.place === 'codealong', JSON.stringify(asked));
    })
    .then(done, stopped);
})();
