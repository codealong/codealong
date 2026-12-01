// Checks that the move confirmation modal (MoveAccount.tsx) keeps the keyboard in the waiting
// window, whose keys work on the session shown: with a call the session waits on, ⌘⏎ and ⌘⌫
// behind the dialog neither allow nor deny it (focusTrap.ts `dialogUp`), Escape closes the dialog
// and not the window, and ⌘⏎ allows again once it's gone. The dialog covers the card, not the
// window (the notch's window is taller than its card).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/move-keys-check.js
(function () {
  var get = function (file) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', file, false);
    xhr.send();
    return xhr.status === 200 ? JSON.parse(xhr.responseText) : [];
  };
  var accounts = get('./accounts.json').filter(function (a) { return a.harness === 'claude' && a.signedIn && !a.disabled; });
  var picked = null;
  var otherName = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_pending' && picked && (args || {}).key === picked) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve({ id: 'p1', label: 'Run `git push`', input: 'git push origin HEAD:main', cannot: null });
    }
    if (cmd === 'session_answer') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(args.answer === 'deny' ? 'Denied.' : 'Allowed.');
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          var other = accounts.filter(function (a) { return a.name !== s.account; })[0];
          if (picked && s.key !== picked) return;
          if (l.hidden || l.device || s.visitor || s.archived || s.harness !== 'claude' || !s.resumeCommand || !other) return;
          s.status = 'needs';
          s.statusSince = Date.now() - 60e3;
          s.lastActivity = s.statusSince;
          s.asks = false;
          s.hosted = false;
          s.stoppable = false;
          picked = s.key;
          otherName = other.name;
        });
      });
      return board;
    });
  };
  var key = function (init) { (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  var dialog = function () { return q('.ca-movedlg'); };

  (async function () {
    try {
      await until(function () { return q('.ca-waiting .ca-composer.is-approval'); }, 20000, 'no call waiting in the waiting window');
      if (!picked || !otherName) return stopped('no Claude Code session with another signed-in Claude Code account to move to');
      var chip = await until(function () { return q('.ca-waiting .ca-composer-buttons .ca-modelmenu-chip'); }, 5000, 'no account chip in the box');
      chip.click();
      var menu = await until(function () { return q('.ca-waiting .ca-composer-buttons .ca-modelmenu .ca-picker'); }, 3000, 'no menu on the chip');
      var moving = await until(function () {
        var sec = all('.ca-picker-section', menu).filter(function (s) {
          var h = q('.ca-quick-acct-name', s);
          return h && h.textContent === otherName;
        })[0];
        return sec && q('.ca-picker-opt', sec);
      }, 3000, 'no account to move to in the chip’s menu');
      moving.click();
      var dlg = await until(dialog, 3000, 'picking another account opened no dialog');
      var scrim = dlg.closest('.ca-scrim');
      check('the dialog covers the card, not the window', getComputedStyle(scrim).position === 'absolute' && scrim.parentElement.classList.contains('ca-reply'), getComputedStyle(scrim).position);
      key({ key: 'Enter', metaKey: true });
      key({ key: 'Backspace', metaKey: true });
      await wait(200);
      check('⌘⏎ and ⌘⌫ behind it neither allow nor deny the call', calls('session_answer').length === 0, JSON.stringify(calls('session_answer').map(function (c) { return c[1]; })));
      key({ key: 'Escape' });
      await until(function () { return !dialog(); }, 3000, 'Escape left the dialog up');
      check('Escape closes the dialog and leaves the window', !!q('.ca-waiting .ca-composer.is-approval'), 'no call shown');
      check('nothing was moved', calls('move_session').length === 0, String(calls('move_session').length));
      document.activeElement && document.activeElement.blur && document.activeElement.blur();
      key({ key: 'Enter', metaKey: true });
      await until(function () { return calls('session_answer').length > 0; }, 3000, '⌘⏎ allowed nothing once the dialog was gone');
      check('once it’s gone, ⌘⏎ allows the call again', calls('session_answer')[0][1].answer === 'allow', JSON.stringify(calls('session_answer')[0][1]));
    } catch (e) {
      return stopped(e);
    }
    done();
  })();
})();
