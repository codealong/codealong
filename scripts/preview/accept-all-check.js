// Checks Codealong's per-session Accept all mode: the quiet toggle chip beside the mode menu in
// a hosted session's composer footer (turning into an alert-tinted Accepting all pill when on) and
// the Accept all button on a hosted tool-call approval card (clicking it invokes
// `set_session_accept_all` with `on: true`).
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
  var toggle = function () { return q('.ca-composer-who .ca-acceptall', panel()); };
  var cardBtn = function (words) {
    return all('button', card()).filter(function (b) { return b.textContent.trim().indexOf(words) === 0; })[0];
  };

  say('accept-all check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return card() && toggle() && cardBtn('Accept all'); }, 5000, 'approval card and accept-all toggle');
    })
    .then(function () { return wait(150); })
    .then(function () {
      check('approval card shows Accept all alongside Deny and Allow', !!cardBtn('Deny') && !!cardBtn('Accept all') && !!cardBtn('Allow'));
      check('footer toggle sits beside the mode chip and starts off', toggle().getAttribute('aria-pressed') === 'false' && toggle().textContent.trim() === 'Accept all', toggle().textContent);
      var who = toggle().closest('.ca-composer-who');
      check('footer toggle does not overflow its container', who.scrollWidth <= who.clientWidth + 1, who.scrollWidth + ' vs ' + who.clientWidth);
      if (window.__accept_all_screenshot === 'off') return;
      // Toggle on via the footer chip first, verify active state, then turn off and test the card button.
      toggle().click();
      return until(function () { return calls('set_session_accept_all').length === 1 && toggle().classList.contains('is-on'); }, 3000, 'toggle on')
        .then(function () {
          check('active toggle reads Accepting all with aria-pressed=true', toggle().getAttribute('aria-pressed') === 'true' && toggle().textContent.trim() === 'Accepting all', toggle().textContent);
          if (window.__accept_all_screenshot === 'on') return;
          toggle().click();
          return until(function () { return calls('set_session_accept_all').length === 2 && !toggle().classList.contains('is-on'); }, 3000, 'toggle off')
            .then(function () {
              cardBtn('Accept all').click();
              return until(function () { return calls('set_session_accept_all').length === 3 && !card(); }, 3000, 'card Accept all click');
            })
            .then(function () {
              var last = calls('set_session_accept_all')[2][1];
              check('card Accept all enables accept-all for the session and clears the card', last.key === picked.key && last.on === true && !card(), JSON.stringify(last));
            });
        });
    })
    .then(done)
    .catch(stopped);
})();
