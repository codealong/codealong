// Checks Codealong's per-session Accept all mode: the switch setting in the foot of a hosted
// session's mode dropdown (turning the mode chip into an alert-tinted pill showing Accepting all
// when active, without taking a second chip in the composer footer) and the Accept all button on a
// hosted tool-call approval card (clicking it invokes `set_session_accept_all` with `on: true`).
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/accept-all-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var picked = null;
  var acceptAllOn = false;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var mine = picked && (args || {}).key === picked.key;
    if (cmd === 'session_pending' && mine) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve({
        id: 'call-accept-all',
        label: 'run_command · `find src-tauri -name "*wire*"`',
        input: 'find src-tauri -name "*wire*"',
        cannot: null,
      });
    }
    if (cmd === 'set_session_accept_all' && mine) {
      window.__calls.push([cmd, args, options]);
      acceptAllOn = !!(args || {}).on;
      return Promise.resolve(acceptAllOn ? 'Accept all is on for this session.' : 'Accept all is off for this session.');
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          if (picked || l.hidden || l.device || s.visitor || s.archived) return;
          s.status = 'needs';
          s.statusSince = Date.now() - 60e3;
          s.asks = false;
          s.hosted = true;
          s.live = true;
          s.acceptAll = acceptAllOn;
          s.excerpt = 'run_command · `find src-tauri -name "*wire*"`';
          s.need = 'approval';
          s.mode = { id: 'auto', kind: 'auto', label: 'Auto', detail: 'Edits files and runs safe commands without asking.' };
          s.modes = [
            { id: 'default', kind: 'skips', label: 'Always proceed', detail: 'Runs commands and edits files without asking.' },
            { id: 'accept-edits', kind: 'edits', label: 'Accept edits', detail: 'Edits files without asking, and asks before commands.' },
            s.mode,
            { id: 'plan', kind: 'plan', label: 'Plan', detail: 'Researches and plans without changing anything.' },
          ];
          picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var panel = function () { return q('.ca-sessinsp'); };
  var card = function () { return q('.ca-composer.is-approval', panel()); };
  var modeChip = function () { return q('.ca-composer-who .ca-modemenu:not(.ca-boxplace) .ca-modemenu-chip', panel()); };
  var standaloneToggle = function () { return q('.ca-composer-who .ca-acceptall', panel()); };
  var menuSwitch = function () { return q('.ca-composer-who .ca-modemenu:not(.ca-boxplace) .ca-picker-foot .ca-mode-acceptall', panel()); };
  var cardBtn = function (words) {
    return all('button', card()).filter(function (b) { return b.textContent.trim().indexOf(words) === 0; })[0];
  };

  say('accept-all check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return card() && modeChip() && cardBtn('Accept all'); }, 5000, 'approval card and mode chip');
    })
    .then(function () { return wait(150); })
    .then(function () {
      check('approval card shows Accept all alongside Deny and Allow', !!cardBtn('Deny') && !!cardBtn('Accept all') && !!cardBtn('Allow'));
      check('no standalone Accept all chip sits beside the mode dropdown', !standaloneToggle(), standaloneToggle() && standaloneToggle().textContent);
      check('mode chip starts quiet without Accepting all', !modeChip().classList.contains('is-acceptall') && modeChip().textContent.trim() === 'Auto', modeChip().textContent);
      var who = modeChip().closest('.ca-composer-who');
      check('mode chip does not overflow its container', who.scrollWidth <= who.clientWidth + 1, who.scrollWidth + ' vs ' + who.clientWidth);
      if (window.__accept_all_screenshot === 'off') return;
      modeChip().click();
      return until(function () { return menuSwitch(); }, 3000, 'Accept all switch inside mode menu')
        .then(function () {
          check(
            'mode dropdown foot shows Dangerously accept all switch starting off',
            menuSwitch().getAttribute('role') === 'switch' &&
              menuSwitch().getAttribute('aria-checked') === 'false' &&
              menuSwitch().textContent.indexOf('Dangerously accept all') !== -1 &&
              menuSwitch().textContent.indexOf('Codealong automatically allows tool calls for this session.') !== -1,
            menuSwitch().textContent,
          );
          if (window.__accept_all_screenshot === 'menu-off') return;
          menuSwitch().click();
          return until(function () { return calls('set_session_accept_all').length === 1 && menuSwitch().classList.contains('is-on'); }, 3000, 'switch on')
            .then(function () {
              check('active switch has aria-checked=true and mode chip turns alert-tinted', menuSwitch().getAttribute('aria-checked') === 'true' && modeChip().classList.contains('is-acceptall') && modeChip().textContent.trim() === 'Auto · Accepting all', modeChip().textContent);
              var whoOn = modeChip().closest('.ca-composer-who');
              check('active mode chip does not overflow its container', whoOn.scrollWidth <= whoOn.clientWidth + 1, whoOn.scrollWidth + ' vs ' + whoOn.clientWidth);
              if (window.__accept_all_screenshot === 'menu-on') return;
              if (window.__accept_all_screenshot === 'on') {
                modeChip().click();
                return until(function () { return !menuSwitch(); }, 3000, 'close mode menu');
              }
              menuSwitch().click();
              return until(function () { return calls('set_session_accept_all').length === 2 && !menuSwitch().classList.contains('is-on'); }, 3000, 'switch off')
                .then(function () {
                  check('toggling off restores quiet mode chip', !modeChip().classList.contains('is-acceptall') && modeChip().textContent.trim() === 'Auto', modeChip().textContent);
                  modeChip().click();
                  return until(function () { return !menuSwitch(); }, 3000, 'close mode menu');
                })
                .then(function () {
                  cardBtn('Accept all').click();
                  return until(function () { return calls('set_session_accept_all').length === 3 && !card(); }, 3000, 'card Accept all click');
                })
                .then(function () {
                  var last = calls('set_session_accept_all')[2][1];
                  check('card Accept all enables accept-all for the session and clears the card', last.key === picked.key && last.on === true && !card(), JSON.stringify(last));
                });
            });
        });
    })
    .then(done)
    .catch(stopped);
})();
