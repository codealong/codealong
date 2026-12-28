// Checks the card of questions docked over the message box dragged by its top edge
// (QuestionsCard.tsx), on a bot's asks with more to read than the card has room for
// (bot-ask-tall-init.js): dragged up, the edge follows the pointer and the question gets the room,
// first what the message waiting under the conversation had, then the header's lines, never the
// title over them; a menu of the header's still shows whole; another ask and a minimized card
// keep the height; dragged down, the conversation gets the room and the card's buttons stay in it;
// a double-click puts it back.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=1440,1000 PREVIEW_INIT=scripts/preview/bot-ask-tall-init.js scripts/preview.sh sessions '' scripts/preview/questions-drag-check.js
(function () {
  // setPointerCapture needs a real pointer: the stand-in keeps the drag going.
  Element.prototype.setPointerCapture = function () {};
  var panel = function () { return q('.ca-sessinsp'); };
  var card = function () { return q('.ca-botask-tray', panel()); };
  var body = function () { return q('.ca-question-body', card()); };
  var head = function () { return q('.ca-sessinsp-head', panel()); };
  var runs = function () { return q('.ca-waitingruns', panel()); };
  var thread = function () { return q('.ca-thread', panel()); };
  var rect = function (el) { return el.getBoundingClientRect(); };
  var grip = function () { return q('.ca-questions-grip', card()); };
  var pointer = function (type, y) { grip().dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: rect(card()).left + 40, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' })); };
  var frames = function () { return wait(80); };
  // Drags the edge up by `by` pixels (down for less than none) and says how far it went.
  var drag = function (by) {
    var from = rect(card()).top;
    pointer('pointerdown', from + 4);
    pointer('pointermove', from + 4 - by);
    return frames().then(function () {
      pointer('pointerup', from + 4 - by);
      return from - rect(card()).top;
    });
  };
  var near = function (a, b) { return Math.abs(a - b) <= 2; };
  var foot = function () { return q('.ca-composer-foot', card()); };
  var usual = 0;
  var box = 0;
  var title = 0;

  say('questions drag check: waiting for the bot’s asks');
  until(function () { return grip() && q('.ca-waitingrun', panel()) && body(); }, 20000, 'the card and the message waiting over it')
    // The panel is laid out once its conversation is in and its fonts are.
    .then(function () {
      var was = 0;
      return until(function () { var h = card().offsetHeight; var same = h === was; was = h; return same && thread().scrollHeight > 200 && document.fonts.status === 'loaded'; }, 10000, 'the panel to stand still');
    })
    .then(function () {
      usual = card().offsetHeight;
      box = rect(card()).bottom;
      title = rect(q('.ca-panelhead', panel())).bottom;
      check('the question is longer than its room', body().scrollHeight > body().clientHeight + 100, body().clientHeight + ' of ' + body().scrollHeight);
      check('the edge says what it does', /Drag to resize/.test(grip().title), grip().title);
      var was = body().clientHeight;
      return drag(40).then(function (went) {
        check('the edge follows the pointer up', near(went, 40), went + 'px of 40');
        check('the question gets the room', near(body().clientHeight - was, 40), was + ' → ' + body().clientHeight);
        check('the message waiting over it gave it', runs().clientHeight < runs().scrollHeight && head().scrollHeight - head().offsetHeight <= 2, 'waiting ' + runs().clientHeight + ' of ' + runs().scrollHeight + ', header ' + head().offsetHeight + ' of ' + head().scrollHeight);
      });
    })
    .then(function () { return drag(600); })
    .then(function () {
      check('dragged all the way, the header’s lines give way', head().offsetHeight < head().scrollHeight - 2, head().offsetHeight + ' of ' + head().scrollHeight);
      check('until the question shows whole, or they’re gone', body().scrollHeight <= body().clientHeight + 1 || head().offsetHeight <= 10, body().clientHeight + ' of ' + body().scrollHeight + ', header ' + head().offsetHeight);
      check('the title over them stays where it was', near(rect(q('.ca-panelhead', panel())).bottom, title));
      check('the card stops under it', rect(card()).top >= title, Math.round(rect(card()).top) + ' < ' + Math.round(title));
      check('the message box stays where it was', near(rect(card()).bottom, box), Math.round(rect(card()).bottom) + ' vs ' + Math.round(box));
      check('the panel holds still', panel().scrollHeight <= panel().clientHeight + 1, panel().clientHeight + ' of ' + panel().scrollHeight);
      return drag(-(card().offsetHeight - usual - 160));
    })
    .then(function () {
      // Some of the header is cut, and its Open menu hangs out of it, whole.
      check('dragged back some, some of the header shows', head().offsetHeight > 10 && head().offsetHeight < head().scrollHeight - 2, head().offsetHeight + ' of ' + head().scrollHeight);
      q('.ca-split-caret', head()).click();
      return until(function () { return q('.ca-menu', head()); }, 3000, 'the header’s Open menu');
    })
    .then(function (menu) {
      var rows = all('button', menu);
      var r = rect(rows[rows.length - 1]);
      var at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      check('its last row can be clicked', !!at && menu.contains(at), at ? at.className : 'nothing');
      document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      return until(function () { return !q('.ca-menu', head()); }, 3000, 'the menu to go');
    })
    .then(function () {
      var tall = card().style.getPropertyValue('--card-h');
      q('.ca-botask-qrow', card()).click();
      return until(function () { return /Sweep decisions/.test(q('.ca-botask-title', card()).textContent); }, 3000, 'another ask').then(function () {
        check('another of its asks keeps the height it can take', card().style.getPropertyValue('--card-h') === tall, tall + ' → ' + card().style.getPropertyValue('--card-h'));
        all('.ca-botask-qrow', card()).filter(function (b) { return /Sign-in links/.test(b.textContent); })[0].click();
        return until(function () { return /Sign-in links/.test(q('.ca-botask-title', card()).textContent); }, 3000, 'the first ask again');
      }).then(function () {
        var was = card().offsetHeight;
        q('.ca-approval-fold', card()).click();
        return until(function () { return card().classList.contains('is-folded'); }, 3000, 'the card minimized').then(function () {
          check('minimized, it’s one line with no edge to drag', !grip() && card().offsetHeight < 60, card().offsetHeight + 'px');
          check('and the header is whole', head().offsetHeight >= head().scrollHeight - 1, head().offsetHeight + ' of ' + head().scrollHeight);
          q('.ca-approval-fold', card()).click();
          return until(function () { return !!grip(); }, 3000, 'the card again');
        }).then(function () { check('shown again, it’s as tall as it was left', near(card().offsetHeight, was), was + ' → ' + card().offsetHeight); });
      });
    })
    .then(function () { return drag(-900); })
    .then(function () {
      check('dragged down, the conversation gets the room', card().offsetHeight < usual || thread().offsetHeight > 28, 'card ' + card().offsetHeight + ' of ' + usual + ', conversation ' + thread().offsetHeight);
      check('the question keeps three lines', body().clientHeight >= 54, body().clientHeight + 'px');
      check('its buttons stay in the card', rect(foot()).bottom <= rect(card()).bottom && card().scrollHeight <= card().clientHeight + 1, card().clientHeight + ' of ' + card().scrollHeight);
      grip().dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
      return frames();
    })
    .then(function () {
      check('a double-click puts it back', near(card().offsetHeight, usual) && !card().classList.contains('is-dragged'), card().offsetHeight + ' vs ' + usual);
    })
    .then(done)
    .catch(stopped);
})();
