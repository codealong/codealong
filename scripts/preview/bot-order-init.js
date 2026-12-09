// Holds Security obligations' row mid-drag above Release captain's under Bots (bot-order-check.js
// has the same bots), for a screenshot of the drag: the row dimmed, the line where it would land
// and the pointer holding the bot's name.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-order-init.js PREVIEW_NAME=bot-order scripts/preview.sh sessions
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotsBand.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  localStorage.removeItem('codealong.botOrder');
  var pointer = function (target, type, x, y) {
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: 1, clientX: x, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  };
  var tick = setInterval(function () {
    var heads = document.querySelectorAll('.ca-orchestrators .ca-lane:not(.is-nested)');
    if (heads.length < 2) return;
    clearInterval(tick);
    var from = heads[1].getBoundingClientRect();
    var to = heads[0].getBoundingClientRect();
    var x = from.left + from.width / 3;
    pointer(heads[1], 'pointerdown', x, from.top + 8);
    pointer(window, 'pointermove', x, from.top - 4);
    pointer(window, 'pointermove', x, to.top + 6);
  }, 50);
})();
