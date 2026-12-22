// Checks reordering the bots under Bots in Sessions (bots.ts `useBotOrder`, SessionsView.tsx
// `botDrag`): they start by name, a bot's row dragged above another's moves there and stays in
// that order, kept as yours, with what's under it going along; it's no pin, and a helper under a
// bot dragged up is pinned, as any session dragged up the list is, moving no bot. ⌃⌘↓ on a bot's
// row moves it down, and dragging it in the sidebar moves it too.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-order-check.js
(function () {
  // With a helper that asks you, which is listed under its bot (its helpers at work ride on its
  // chip: boardLists.ts `botFamilyListed`).
  window.__BOTS__ = { asks: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  localStorage.removeItem('codealong.botOrder');
  var pointer = function (target, type, x, y) {
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  };
  var box = function (el) { return el.getBoundingClientRect(); };
  /** Presses on `el`, moves to `y` by way of a step, and lets go there. */
  var drag = function (el, y) {
    var r = box(el);
    var x = r.left + r.width / 2;
    pointer(el, 'pointerdown', x, r.top + 8);
    pointer(window, 'pointermove', x, r.top + 8 - 12);
    pointer(window, 'pointermove', x, y);
    return wait(50).then(function () {
      var shown = { ghost: (q('.ca-dragghost') || {}).textContent || '', line: !!q('.ca-orchestrators .is-drop-before, .ca-orchestrators .is-drop-after') };
      pointer(window, 'pointerup', x, y);
      return wait(100).then(function () { return shown; });
    });
  };
  // The bots' own rows, in the order they're listed, by their bots' names.
  var heads = function () { return all('.ca-orchestrators .ca-lane:not(.is-nested)'); };
  var names = function () { return heads().map(function (r) { return /Security obligations/.test(r.textContent) ? 'sec' : /Release captain/.test(r.textContent) ? 'rel' : '?'; }); };
  var saved = function () { return JSON.parse(localStorage.getItem('codealong.botOrder') || '[]'); };
  say('bot order check: waiting for Sessions');
  until(function () { return heads().length >= 2 && q('.ca-orchestrators .ca-lane.is-nested'); }, 20000, 'two bots under Bots, one with helpers')
    .then(function () {
      check('the bots start by name', names().join(',') === 'rel,sec', names().join(','));
      check('each bot’s row can be dragged', heads().every(function (r) { return !!r.querySelector(':scope > .ca-grip') && r.hasAttribute('data-pin-index'); }));
      check('and is no pin', heads().every(function (r) { return !r.classList.contains('is-pinned'); }));
      var sec = heads()[1];
      return drag(sec, box(heads()[0]).top + 4);
    })
    .then(function (shown) {
      check('the pointer holds the bot by its name, saying no Pin', /Security obligations/.test(shown.ghost) && !/Pin/.test(shown.ghost), shown.ghost);
      check('a line shows where it lands', shown.line);
      return until(function () { return names()[0] === 'sec'; }, 3000, 'Security obligations first');
    })
    .then(function () {
      check('dropped above the other, it’s first', names().join(',') === 'sec,rel', names().join(','));
      check('and the order is kept as yours', saved().join(',') === 'b-sec,b-rel', JSON.stringify(saved()));
      check('nothing was pinned', sent('set_pinned').length === 0, JSON.stringify(sent('set_pinned')));
      var first = heads()[0];
      var nested = first.nextElementSibling;
      check('its helpers went with it', !!nested && nested.classList.contains('is-nested'), nested && nested.className);
      // A helper under it, dragged up above the bots, lands in the list around them: it's pinned.
      var helper = all('.ca-orchestrators .ca-lane.is-nested')[0];
      var key = helper.id.split('::').pop();
      return drag(helper, box(first).top + 2).then(function (shown) {
        var pins = sent('set_pinned').map(function (a) { return a.keys; });
        check('a helper dragged up from under a bot says Pin', /Pin/.test(shown.ghost), shown.ghost);
        check('and is pinned first', pins.length === 1 && pins[0][0] === key, JSON.stringify(pins) + ' ' + key);
      });
    })
    .then(function () {
      check('and moves no bot', names().join(',') === 'sec,rel' && saved().join(',') === 'b-sec,b-rel', names().join(',') + ' ' + JSON.stringify(saved()));
      // ⌃⌘↓ on the first bot's row moves it below the other.
      heads()[0].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return wait(100);
    })
    .then(function () {
      (document.activeElement && document.activeElement.blur && document.activeElement !== document.body) && document.activeElement.blur();
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', code: 'ArrowDown', ctrlKey: true, metaKey: true, bubbles: true, cancelable: true }));
      return until(function () { return names()[0] === 'rel'; }, 3000, 'Release captain first again');
    })
    .then(function () {
      check('⌃⌘↓ moves a bot down among the bots', names().join(',') === 'rel,sec' && saved().join(',') === 'b-rel,b-sec', names().join(',') + ' ' + JSON.stringify(saved()));
      // And in the sidebar (SideBots.tsx), which lists the same bots in the same order.
      var side = all('.ca-sidebot');
      return drag(side[1], box(side[0]).top + 2).then(function () {
        return until(function () { return names()[0] === 'sec'; }, 3000, 'Security obligations first again');
      });
    })
    .then(function () {
      check('and it has a grip to say so', !!q('.ca-sidebot > .ca-grip'));
      check('dragged in the sidebar, a bot moves in both', /Security obligations/.test(all('.ca-sidebot')[0].textContent) && saved().join(',') === 'b-sec,b-rel', JSON.stringify(saved()));
      done();
    }, stopped);
})();
