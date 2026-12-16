// Checks the terminals of a session on another Mac (remote_terminals.rs, terminals.ts
// `useSessionTerminals`): its menu offers New terminal where that Mac shows its terminals here,
// ⌃` opens one there for it, by the key that names its Mac, its drawer lists what that Mac lists
// under it, what's typed goes to the terminal by its id here, and it stays in this window (no Pop
// it out).
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-terminal-check.js
(function () {
  // This runs before the app's script: the first session on the Mac mini is Your turn, and
  // nothing else waits on you; the Mac mini shows its terminals here.
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var picked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  var quiet = function (s) {
    if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle';
    s.snoozedUntil = undefined;
    s.raised = undefined;
  };
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd === 'get_board') {
      return p.then(function (board) {
        board.lanes.forEach(function (l) { l.sessions.forEach(quiet); });
        return board;
      });
    }
    if (cmd !== 'devices') return p;
    return p.then(function (view) {
      (view.devices || []).forEach(function (d) { if (d.short === '9f8e7d6c5b') d.terminals = true; });
      (view.lanes || []).forEach(function (l) {
        l.sessions.forEach(function (s) {
          quiet(s);
          if (picked || l.device.short !== '9f8e7d6c5b' || s.visitor) return;
          s.status = 'unread';
          s.statusSince = Date.now() - 10 * 60e3;
          s.lastActivity = s.statusSince;
          s.archived = false;
          s.asks = false;
          s.title = 'Far T';
          picked = { key: s.key, lane: l.id };
        });
      });
      return view;
    });
  };

  var title = function () { var t = document.querySelector('.ca-sessinsp-title'); return t ? t.textContent : null; };
  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var key = function (init) { (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  var tabs = function () { return all('.ca-sessinsp .ca-termtab-label').map(function (t) { return t.textContent; }); };

  say('remote terminal check: waiting for the Mac mini’s session');
  until(function () { return !!row(); }, 20000, 'no session on the Mac mini (run with PREVIEW_DEVICES)')
    .then(function () { return wait(300); })
    .then(function () { return menuOf(row()); })
    .then(function (labels) {
      check('its menu offers New terminal', labels.indexOf('New terminal') >= 0, labels.join(' | '));
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      return until(function () { return title() === 'Far T'; }, 3000, 'its panel');
    })
    .then(function () {
      check('its terminals are asked of its Mac by its key', calls('session_terminals').some(function (c) { return c[1].key === picked.key; }));
      check('with none, it has no drawer', !q('.ca-sessinsp .ca-termdrawer'));
      key({ key: '`', code: 'Backquote', ctrlKey: true });
      return until(function () { return tabs().length === 1 && !!q('.ca-sessinsp .ca-term'); }, 5000, 'the terminal ⌃` opened');
    })
    .then(function () {
      var opened = calls('terminal_open').map(function (c) { return c[1]; });
      check('⌃` opens a shell under it there, by the key that names its Mac', opened.length === 1 && opened[0].key === picked.key && opened[0].command === null, JSON.stringify(opened));
      var plus = q('.ca-sessinsp .ca-termdrawer-act[aria-label="New terminal"]');
      check('+ says it opens one on its machine', !!plus && plus.title === 'New terminal in this session’s folder, on its machine', plus && plus.title);
      check('it stays in this window', !q('.ca-sessinsp .ca-termdrawer-act[aria-label="Pop it out"]'));
      var field = q('.ca-sessinsp .ca-term textarea');
      field.focus();
      field.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: 'l', code: 'KeyL' }));
      return until(function () { return calls('terminal_input').length > 0; }, 3000, 'what was typed');
    })
    .then(function () {
      var typed = calls('terminal_input')[0][1];
      check('what’s typed goes to it by its id here', /^@9f8e7d6c5b:term-preview-/.test(typed.id), JSON.stringify(typed));
    })
    .catch(function (e) { check('ran', false, String(e) + ' at ' + title()); })
    .then(done);
})();
