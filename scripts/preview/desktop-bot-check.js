// Checks a bot pinned to the desktop (DesktopBot.tsx), Security obligations with two open asks
// (`window.__BOTS__`). In the desktop view: its face with where it stands at its corner and no
// card around it; its window kept on the face as it takes its size (`fit_desktop`'s keep); its
// asks in a bubble over the face, out toward the middle of the screen, with its choices to click
// and no box to type into, Write… opening its session's peek and a choice answering it; the bubble
// under the face where there's no room above; a click on the face showing its session in the peek;
// and its menu, the bot's, with Show in Codealong and Remove from desktop. In Sessions: a bot's
// face pins the bot from its menu, as its session's menu does, and dragged out of the window.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_PIN=bot scripts/preview.sh desktop '' scripts/preview/desktop-bot-check.js
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/desktop-bot-check.js
(function () {
  window.__BOTS__ = { asking: true };
  localStorage.setItem('codealong.project', 'All projects');
  var click = function (el, n) { el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: n || 1 })); };
  var buttonOf = function (text, root) { return all('button', root).find(function (b) { return b.textContent.trim() === text; }); };
  var rect = function (sel) { return q(sel).getBoundingClientRect(); };

  if (window.__CODEALONG_DESKTOP__) {
    // Where the window is on a 1512 by 944 screen, as WebKit tells the page: near its right edge,
    // well down it, until the check moves it to the top.
    var at = { x: 1300, y: 500 };
    Object.defineProperty(window, 'screenX', { configurable: true, get: function () { return at.x; } });
    Object.defineProperty(window, 'screenY', { configurable: true, get: function () { return at.y; } });
    Object.defineProperty(window.screen, 'availWidth', { configurable: true, value: 1512 });
    Object.defineProperty(window.screen, 'availHeight', { configurable: true, value: 944 });
    var feed = null;
    var session = null;
    say('desktop bot check: waiting for the face');
    until(function () { return q('.ca-deskbot-face') && q('.ca-deskbot-bubble .ca-botask-tray'); }, 20000, 'the bot’s face and its asks')
      .then(function () { return window.__TAURI_INTERNALS__.invoke('desktop_feed'); })
      .then(function (f) {
        feed = f;
        session = f.bots[0].session;
        check('the card is the bot’s face, with no card around it', !q('.ca-desk-card') && q('.ca-deskbot-face .ca-emblem') && q('.ca-deskbot-face .ca-emblem').textContent === '🛡️');
        check('where it stands is at its corner: it needs you, asking', !!q('.ca-deskbot-badge .ca-glyph--needs'), q('.ca-deskbot-badge').innerHTML.slice(0, 80));
        check('it says so to a reader', /Security obligations, needs you/.test(q('.ca-deskbot-face').getAttribute('aria-label')), q('.ca-deskbot-face').getAttribute('aria-label'));
        return wait(300);
      })
      .then(function () {
        var face = rect('.ca-deskbot-face');
        var bubble = rect('.ca-deskbot-bubble');
        check('its asks pop up over its face', q('.ca-deskbot').classList.contains('is-up') && bubble.bottom <= face.top, JSON.stringify([bubble.bottom, face.top]));
        check('out to its left, toward the middle of the screen', q('.ca-deskbot').classList.contains('is-left') && Math.abs(bubble.right - face.right) < 1 && bubble.left < face.left, JSON.stringify([bubble.left, bubble.right, face.left, face.right]));
        var fit = last('fit_desktop');
        var root = rect('.ca-deskbot');
        check('its window fits it, keeping its face where it is', fit && fit.keep && fit.keep[0] === Math.round(face.left + face.width / 2) && fit.keep[1] === Math.round(face.top + face.height / 2) && fit.width === Math.ceil(root.width) + 24 && fit.height === Math.ceil(root.height) + 24, JSON.stringify(fit));
        var tray = q('.ca-deskbot-bubble .ca-botask-tray');
        check('the oldest ask is open, with its choices', /Image library advisory/.test(tray.textContent) && all('.ca-question-choice', tray).length === 2, tray.textContent.slice(0, 120));
        check('the other waits under it', all('.ca-botask-qrow', tray).length === 1);
        check('with no box to type into: the card never takes the keyboard', !q('.ca-question-own', tray));
        click(buttonOf('Write…', tray));
        return wait(200);
      })
      .then(function () {
        var p = last('peek_open');
        check('Write… opens its session’s peek from the face, for your own words', p && p.key === session && p.face === true && p.pill && p.pill.w === 48, JSON.stringify(p));
        click(all('.ca-question-choice', q('.ca-deskbot-bubble'))[1]);
        // Once the page has drawn the pick, Answer is on.
        return wait(100);
      })
      .then(function () {
        click(buttonOf('Answer', q('.ca-deskbot-bubble')));
        return wait(300);
      })
      .then(function () {
        var op = (last('bot_op') || {}).op || {};
        check('a choice clicked answers it', op.op === 'answer' && op.id === 'b-sec' && op.ask_id === 'ask-pin-v4' && JSON.stringify(op.answers || {}).indexOf('Pin v4 and wait') >= 0, JSON.stringify(op));
        check('and the next ask takes its place', !/Image library advisory/.test(q('.ca-deskbot-bubble').textContent));
        // Answered and gone, then asking again with the window at the top of the screen.
        var none = JSON.parse(JSON.stringify(feed));
        none.bots[0].asks = [];
        window.__emit('desktop-feed', none);
        return wait(200);
      })
      .then(function () {
        check('with nothing asked, the face alone', !q('.ca-deskbot-bubble'));
        at = { x: 1300, y: 37 };
        window.__emit('desktop-feed', feed);
        return until(function () { return q('.ca-deskbot-bubble .ca-botask-tray'); }, 3000, 'the asks again');
      })
      .then(function () {
        var face = rect('.ca-deskbot-face');
        var bubble = rect('.ca-deskbot-bubble');
        check('with no room over it, under it', q('.ca-deskbot').classList.contains('is-down') && bubble.top >= face.bottom, JSON.stringify([bubble.top, face.bottom]));
        var opened = calls('peek_open').length;
        click(q('.ca-deskbot-face'));
        return wait(500).then(function () { return opened; });
      })
      .then(function (opened) {
        var p = last('peek_open');
        check('a click on the face shows its session in the peek, its tail at the face', calls('peek_open').length === opened + 1 && p.key === session && p.focus === true && p.face === true, JSON.stringify(p));
        return menuOf(q('.ca-deskbot-face'));
      })
      .then(function (labels) {
        check('its menu is the bot’s, with Snooze, Show in Codealong and Remove from desktop', labels.indexOf('Start afresh') >= 0 && labels.some(function (l) { return l.indexOf('Snooze › ') === 0; }) && labels.indexOf('Show in Codealong') >= 0 && labels.indexOf('Remove from desktop') >= 0 && labels.indexOf('Edit bot…') < 0, labels.join('|'));
        menuItem('Remove from desktop')();
        return wait(100);
      })
      .then(function () {
        var u = last('unpin_from_desktop');
        check('Remove from desktop takes the bot off', u && u.pin.ref === 'bot' && u.pin.key === 'b-sec', JSON.stringify(u));
        done();
      })
      .catch(stopped);
    return;
  }

  var face = function (name) { return all('.ca-sidebot').find(function (f) { return f.getAttribute('aria-label').indexOf(name) === 0; }); };
  say('desktop bot check: waiting for the sidebar’s bots');
  until(function () { return face('Security obligations') && face('Release captain'); }, 20000, 'the bots’ faces')
    .then(function () { return menuOf(face('Security obligations')); })
    .then(function (labels) {
      check('a bot’s session’s menu pins the bot', labels.indexOf('Pin to desktop') >= 0, labels.join('|'));
      menuItem('Pin to desktop')();
      return wait(100);
    })
    .then(function () {
      var p = last('pin_to_desktop');
      check('as its face, which follows it across its sessions', p && p.pin.ref === 'bot' && p.pin.key === 'b-sec', JSON.stringify(p));
      return menuOf(face('Release captain'));
    })
    .then(function (labels) {
      check('so does the menu of one with no session', labels.indexOf('Pin to desktop') >= 0 && labels.indexOf('Edit bot…') >= 0, labels.join('|'));
      menuItem('Pin to desktop')();
      return wait(100);
    })
    .then(function () {
      var p = last('pin_to_desktop');
      check('pinning that bot', p && p.pin.ref === 'bot' && p.pin.key === 'b-rel', JSON.stringify(p));
      var f = face('Security obligations');
      var r = f.getBoundingClientRect();
      f.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, buttons: 1, clientX: r.left + 5, clientY: r.top + 5 }));
      window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, buttons: 1, clientX: r.left + 40, clientY: r.top + 30 }));
      return wait(100);
    })
    .then(function () {
      var d = last('drag_to_desktop');
      check('dragging a face starts pinning its bot, which the engine follows out of the window', d && d.pin.ref === 'bot' && d.pin.key === 'b-sec', JSON.stringify(d));
      window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, clientX: 10, clientY: 10 }));
      done();
    })
    .catch(stopped);
})();
