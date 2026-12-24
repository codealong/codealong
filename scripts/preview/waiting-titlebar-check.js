// Checks the waiting window's title bar (waiting.rs, SessionPanel.tsx `Hotkeys.titleBar`): the
// window has none of its own, so the head of the card (PanelHead.tsx) is one. It drags the window,
// its mark and name start clear of the window's buttons and are level with them (waiting.rs puts
// them 18 to 72 points in, their middle 26 down), at actual size and at a zoom, which the window's
// buttons don't take; and narrow, its buttons stay on that one line rather than run past its end.
// With a PR shown its card's head is one too (the second run). The window's buttons themselves are
// native, so not here.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/waiting-titlebar-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/waiting-review-init.js scripts/preview.sh waiting '' scripts/preview/waiting-titlebar-check.js
(function () {
  var latest = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.zoom = 100;
      latest = board;
      return board;
    });
  };

  var strip = function () { return q('.ca-waiting .ca-panelhead'); };
  var name = function () { return q('.ca-panelhead-name > h3', strip()); };
  /** Where the head's line is, in the window's points: where its mark starts, and its name's
   *  middle. */
  var firstLine = function () {
    var r = name().getBoundingClientRect();
    return { left: q('.ca-panelhead-mark', strip()).getBoundingClientRect().left, middle: r.top + r.height / 2 };
  };
  var near = function (a, b, by) { return Math.abs(a - b) <= by; };
  var at = function (l) { return 'starts at ' + l.left.toFixed(1) + ', its middle ' + l.middle.toFixed(1) + ' down'; };

  say('waiting title bar check: waiting for the card');
  until(function () { return !!strip() && !!name() && !!latest; }, 30000, 'the card’s head')
    .then(function () { return wait(500); })
    .then(function () {
      var s = strip();
      check('the head is the window’s title bar', s.classList.contains('is-titlebar'), s.className);
      check('and drags the window from anywhere but its buttons', s.getAttribute('data-tauri-drag-region') === 'deep', String(s.getAttribute('data-tauri-drag-region')));
      check('it’s at the top of the window', near(s.getBoundingClientRect().top, 0, 0.5), 'top ' + s.getBoundingClientRect().top);
      var l = firstLine();
      check('its line starts clear of the window’s buttons', near(l.left, 88, 1), at(l));
      check('and is level with them', near(l.middle, 26, 1), at(l));
      var buttons = all('.ca-hotkey', s);
      check('its buttons are on that line at this width', buttons.length > 0 && buttons.every(function (b) { var r = b.getBoundingClientRect(); return near(r.top + r.height / 2, 26, 1); }), buttons.length + ' buttons');
      // At a zoom the card draws bigger, and the window's buttons don't.
      window.__emit('board', Object.assign({}, latest, { zoom: 125, generatedAt: latest.generatedAt + 1 }));
      return until(function () { return getComputedStyle(q('.ca-waiting .ca-reply')).zoom === '1.25'; }, 5000, 'the card at 125%');
    })
    .then(function () { return wait(300); })
    .then(function () {
      var l = firstLine();
      check('at 125% it still starts clear of them', near(l.left, 88, 1.5), at(l));
      check('and is still level with them', near(l.middle, 26, 1.5), at(l));
      window.__emit('board', Object.assign({}, latest, { zoom: 100, generatedAt: latest.generatedAt + 2 }));
      return until(function () { return getComputedStyle(q('.ca-waiting .ca-reply')).zoom === '1'; }, 5000, 'the card at actual size');
    })
    .then(function () {
      // At its narrowest (waiting.rs `MIN_SIZE`), its name and buttons stay on that line.
      var root = q('.ca-waiting');
      root.style.width = '520px';
      return wait(300).then(function () {
        var buttons = all('.ca-hotkey', strip()).filter(function (b) { return b.getClientRects().length > 0; });
        var l = firstLine();
        check('narrow, it’s on the same line, clear of the window’s buttons', near(l.left, 88, 1) && near(l.middle, 26, 1), at(l));
        check('its buttons level with them', buttons.every(function (b) { var r = b.getBoundingClientRect(); return near(r.top + r.height / 2, 26, 1); }), buttons.length + ' buttons');
        check('its name keeps some room', name().getBoundingClientRect().width >= 60, Math.round(name().getBoundingClientRect().width) + ' wide');
        check('nothing in the head goes past its end', buttons.every(function (b) { return b.getBoundingClientRect().right <= 520.5; }), 'last ends at ' + buttons.pop().getBoundingClientRect().right.toFixed(1));
        root.style.width = '';
      });
    })
    .then(done, stopped);
})();
