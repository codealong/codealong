// Checks the card of a PR's questions over its box (PrAsked.tsx, QuestionsCard.tsx) beside a
// description far longer than the panel, in the PRs view's panel and on the PR's card in the waiting
// window: the details give up their room before the card does, as a session's conversation does
// (SessionThread.css), so the question shows whole however long the description; dragged down by
// its top edge, the card gives the details room, and dragged up again it takes it back (asked
// 2026-12-29: the two shrank by their sizes, which left the card at its least, a sliver to scroll
// the choices in, and a drag up didn't make it any taller).
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/pr-asked-init.js scripts/preview.sh prs '' scripts/preview/pr-asked-room-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/pr-asked-init.js scripts/preview.sh waiting '' scripts/preview/pr-asked-room-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  // setPointerCapture needs a real pointer: the stand-in keeps the drag going.
  Element.prototype.setPointerCapture = function () {};
  var para = '<p>What the change does, in a paragraph long enough to wrap over a line or two of the panel, so that with the rest the description is far taller than the panel has room for.</p>';
  mockInvoke({
    pr_detail: function () {
      return { bodyHtml: Array(60).join(para), mergeable: null, commits: 3, reviews: [], requested: [], comments: [], files: [], moreFiles: false };
    },
    pr_agent_reviews: [],
  });
  var card = function () { return q('.ca-prasked'); };
  var question = function () { return q('.ca-question-body', card()); };
  var details = function () { return q('.ca-prbody').closest('.ca-prinsp'); };
  var grip = function () { return q('.ca-questions-grip', card()); };
  var rect = function (el) { return el.getBoundingClientRect(); };
  var near = function (a, b) { return Math.abs(a - b) <= 2; };
  var pointer = function (type, y) { grip().dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: rect(card()).left + 40, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' })); };
  // Drags the card's top edge up by `by` pixels (down for less than none), and waits for it to take
  // the height asked for.
  var drag = function (by) {
    var from = rect(card()).top;
    var was = card().style.getPropertyValue('--card-h');
    pointer('pointerdown', from + 4);
    pointer('pointermove', from + 4 - by);
    return until(function () { return card().style.getPropertyValue('--card-h') !== was; }, 3000, 'the card to take the height it’s dragged to').then(function () {
      pointer('pointerup', from + 4 - by);
    });
  };
  // Whether the question and the card show all they hold, without scrolling.
  var whole = function () { return question().scrollHeight <= question().clientHeight + 1 && card().scrollHeight <= card().clientHeight + 1; };
  var said = function () { return 'card ' + card().clientHeight + ' of ' + card().scrollHeight + ', question ' + question().clientHeight + ' of ' + question().scrollHeight + ', details ' + details().clientHeight; };
  // Waits for the card and the details beside it to stand still.
  var settled = function () {
    var was = '';
    return until(function () { var now = card().offsetHeight + ' ' + details().clientHeight; var same = now === was; was = now; return same; }, 5000, 'the panel to stand still');
  };

  try {
    say('pr asked room check: waiting for the PR’s questions');
    await until(function () { return card() || q('.ca-prrow'); }, 20000, 'a PR');
    if (!card()) {
      var row = all('.ca-prrow').filter(function (r) { return (q('.ca-prrow-num', r) || {}).textContent === '#' + window.askedPr; })[0];
      if (!row) throw new Error('no row for #' + window.askedPr);
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    }
    await until(function () { return card() && question() && grip() && all('.ca-prbody > p').length > 50 && document.fonts.status === 'loaded'; }, 10000, 'the questions beside the long description');
    await settled();

    check('the description has far more than the panel has room for', details().scrollHeight > details().clientHeight + 400, details().scrollHeight + ' in ' + details().clientHeight);
    check('the question shows whole beside it, not a sliver to scroll in', whole(), said());
    var usual = card().offsetHeight;
    var room = details().clientHeight;

    await drag(-60);
    await settled();
    check('dragged down, the card is shorter by as much', near(card().offsetHeight, usual - 60), card().offsetHeight + ' from ' + usual);
    check('and the details have that room', near(details().clientHeight, room + 60), details().clientHeight + ' from ' + room);

    await drag(300);
    await settled();
    check('dragged up again, it takes the room back, as tall as the question needs', near(card().offsetHeight, usual) && whole(), card().offsetHeight + ' from ' + usual + ', ' + said());
    check('and what answers it is in the card', rect(q('.ca-composer-foot', card())).bottom <= rect(card()).bottom + 1);
  } catch (e) {
    check('the check ran', false, String(e && e.message || e));
  }
  done();
})();
