// Checks a session's card (SessionCard.tsx), the same in the bar's peek, a session kept on the
// desktop and the waiting window: its header leaves snoozing, archiving and pinning to its menu,
// and has Main window beside the ways to open it (in a kept session, Put back in main window), unless
// its Open button goes to the main window (a session Codealong runs); the ⋯ button and a right-click give that menu, with the
// Sessions list's shortcuts beside what they run; and the shortcuts run them (⌃⌘P pins, ⌃⌘R
// renames, ⌘E marks seen, ⌃⌘A archives).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh peek '' scripts/preview/card-check.js
//   PREVIEW_WAIT=60000 scripts/preview.sh kept '' scripts/preview/card-check.js
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/card-check.js
// Marking seen is checked where the session shown waits on you.
(function () {
  var head = function () { return document.querySelector('.ca-reply .ca-sessinsp-head'); };
  var button = function (label) { return document.querySelector('.ca-reply .ca-sessinsp-head button[aria-label="' + label + '"]'); };
  // Main window, or an Open button that says it goes to the main window in its place. A kept
  // session's puts it back there, as the main window's panel leaves a kept session to its window.
  var mainLabel = window.__CODEALONG_KEPT__ ? 'Put back in main window' : 'Open in main window';
  var toMain = function () { return !!button(mainLabel) !== /in main window/.test(head().querySelector('.ca-sessinsp-tools').textContent); };
  var key =function (init) { window.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  var chord = function (letter) { key({ key: letter, code: 'Key' + letter.toUpperCase(), metaKey: true, ctrlKey: true }); };
  var menu = function () { var m = calls('plugin:menu|new'); return m.length ? m[m.length - 1][1].options.items : []; };
  var said = function (items) { return items.filter(function (i) { return i.text; }).map(function (i) { return i.text + (i.accelerator ? '=' + i.accelerator : ''); }); };
  var has = function (list, text) { return list.some(function (t) { return t === text || t.indexOf(text + '=') === 0; }); };
  // Mark as seen is there for a session with a turn to see, which the header's check says, or the
  // strip's Seen where the card has the strip (the waiting window) and the header leaves it out.
  var seenKey = function () { return Array.prototype.filter.call(document.querySelectorAll('.ca-reply .ca-hotkeys .ca-hotkey'), function (b) { return b.textContent.indexOf('Seen') === 0; })[0]; };
  var whole = function (list, seenable) {
    // Snooze reads as Snoozed until … on a session that's snoozed now, as the real board may have.
    return has(list, mainLabel) && has(list, 'Pin to desktop') && list.some(function (t) { return /^Snooze(d until .*)?$/.test(t); }) && list.some(function (t) { return /^(Archive|Archive in Codex)=Ctrl\+Cmd\+A$/.test(t); }) && list.some(function (t) { return /^(Pin|Unpin) session=Ctrl\+Cmd\+P$/.test(t); }) && (list.indexOf('Mark as seen=Cmd+E') >= 0) === seenable;
  };
  var seenable = false;

  say('card check: waiting for the session');
  until(function () { return !!head(); }, 20000)
    .then(function () { return wait(400); })
    .then(function () {
      var strip = seenKey();
      seenable = strip ? !strip.disabled : !!button('Mark as seen');
      check('the header keeps to opening it, Main window, the check and ⋯', !button('Snooze') && !button('Snoozed') && !button('Archive') && toMain() && !!button('More'), head().querySelector('.ca-sessinsp-tools').textContent);
      check('with the strip above, its Seen stands for the check', !strip || !button('Mark as seen'));
      button('More').click();
      return wait(200);
    })
    .then(function () {
      var first = said(menu());
      check('⋯ has the session’s menu, with its shortcuts', whole(first, seenable), first.join(', '));
      var n = calls('plugin:menu|new').length;
      rightClick(document.querySelector('.ca-reply .ca-sessinsp-meta'));
      return wait(200).then(function () {
        var second = said(menu());
        check('a right-click has the same menu', calls('plugin:menu|new').length === n + 1 && second.join('|') === first.join('|'), second.join(', '));
      });
    })
    .then(function () {
      chord('p');
      return wait(100);
    })
    .then(function () {
      var p = last('set_pinned');
      check('⌃⌘P pins it in Sessions', !!p && p.keys.length > 0, JSON.stringify(p && p.keys.slice(0, 2)));
      key({ key: 'a', code: 'KeyA', metaKey: true });
      key({ key: 'a', code: 'KeyA' });
      check('⌘A and a plain letter archive nothing', calls('archive_session').length === 0);
      chord('r');
      return wait(200);
    })
    .then(function () {
      var name = document.querySelector('.ca-reply .ca-sessinsp-name');
      check('⌃⌘R shows its name ready to change', !!name);
      chord('a');
      check('and the shortcuts wait while it is typed', calls('archive_session').length === 0);
      if (name) name.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      return wait(300);
    })
    .then(function () {
      // Leaving the name puts the peek away; the preview's peek stays, and a kept session and
      // the waiting window never leave. In the waiting window ⌘E goes on to the next, which
      // ⌃⌘A archives.
      key({ key: 'e', code: 'KeyE', metaKey: true });
      return wait(200).then(function () {
        check('⌘E marks it seen, when it has a turn to see', calls('mark_seen').length === (seenable ? 1 : 0), String(calls('mark_seen').length));
        chord('a');
        return wait(200);
      }).then(function () {
        check('⌃⌘A archives it', calls('archive_session').length === 1, String(calls('archive_session').length));
      });
    })
    .then(done)
    .catch(stopped);
})();
