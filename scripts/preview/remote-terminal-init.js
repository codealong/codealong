// The drawer under a session on another Mac (remote-terminal-check.js checks it), for a screenshot:
// a shell opened there by ⌃` with a line typed.
//   PREVIEW_FIXTURE=1 PREVIEW_WAIT=6000 PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_INIT=scripts/preview/remote-terminal-init.js PREVIEW_NAME=remote-terminal scripts/preview.sh sessions
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  var picked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  var quiet = function (s) { if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle'; s.snoozedUntil = undefined; s.raised = undefined; };
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd === 'get_board') return p.then(function (b) { b.lanes.forEach(function (l) { l.sessions.forEach(quiet); }); return b; });
    if (cmd !== 'devices') return p;
    return p.then(function (view) {
      (view.devices || []).forEach(function (d) { if (d.short === '9f8e7d6c5b') d.terminals = true; });
      (view.lanes || []).forEach(function (l) {
        l.sessions.forEach(function (s) {
          quiet(s);
          if (picked || l.device.short !== '9f8e7d6c5b' || s.visitor) return;
          s.status = 'unread'; s.statusSince = Date.now() - 10 * 60e3; s.lastActivity = s.statusSince; s.archived = false; s.asks = false;
          picked = { key: s.key, lane: l.id };
        });
      });
      return view;
    });
  };
  var tries = 0;
  var later = function (f) { if (++tries < 400) setTimeout(f, 50); };
  var typed = false;
  var go = function () {
    var row = picked && document.getElementById('row-' + picked.lane + '::' + picked.key);
    if (!row) return later(go);
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    var key = function () {
      var panel = document.querySelector('.ca-sessinsp[data-shows-session="' + picked.key + '"]');
      if (!panel) return later(key);
      (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: '`', code: 'Backquote', ctrlKey: true }));
      var type = function () {
        var field = document.querySelector('.ca-sessinsp .ca-term textarea');
        if (!field) return later(type);
        if (typed) return;
        typed = true;
        field.focus();
        'npm test'.split('').forEach(function (c) { field.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: c, code: c === ' ' ? 'Space' : 'Key' + c.toUpperCase() })); });
      };
      type();
    };
    key();
  };
  go();
})();
