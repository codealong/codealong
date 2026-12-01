// Checks LaTeX math in a reply (Markdown.tsx, math.ts): inline $n$, $n - 1$, $0$, \(…\) and
// display $$…$$ render as native MathML once Temml loads lazily; wide display equations scroll
// sideways inside the reply rather than widening the thread; currency, shell variables and code
// spans stay untouched. The conversation is a stand-in, on the first session:
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/thread-math-check.js
// As PREVIEW_INIT (with PREVIEW_NAME=thread-math) it leaves the panel open on it, for a
// screenshot.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var REPLY = [
    'A **Borda point** comes from the **Borda count**, a ranked-voting method that turns each judge’s ranking into points and sums them across judges.',
    '',
    'With $n$ options, a judge awards $n - 1$ points for 1st place, $n - 2$ for 2nd, down to $0$ for last — complexity \\(O(n \\log n)\\).',
    '',
    '$$',
    'S(c) = \\sum_{j=1}^{m} \\bigl(n - r_j(c)\\bigr) = \\frac{n(n - 1)}{2} - \\sum_{j=1}^{m} \\bigl(r_j(c) - 1\\bigr) + \\alpha_1 + \\alpha_2 + \\alpha_3',
    '$$',
    '',
    '- Currency stays plain: costs $5 to $10 (about $5-$10), and shell vars like $HOME/$USER or ${foo}/${bar} stay plain.',
    '- Code wins over math: `$n$` and `$n - 1$` stay inline code.',
  ].join('\n');
  var picked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_page' && picked && (args || {}).key === picked.key) {
      var at = Date.now() - 9 * 60e3;
      var item = function (kind, text, n) { return { at: at + n * 1000, kind: kind, text: text, failed: false, cursor: n, n: 0 }; };
      return Promise.resolve({
        before: null,
        after: 2,
        items: [item('you', 'what is a borda point?', 0), item('agent', REPLY, 1)],
      });
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (!picked && !l.hidden && !s.visitor && !s.archived) picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var maths = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-sessinsp .ca-md math')); };

  say('thread math check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return maths().length === 6; }, 10000);
    })
    .then(function () {
      var all = maths();
      var nsOk = all.every(function (el) { return el.namespaceURI === 'http://www.w3.org/1998/Math/MathML'; });
      check('all inline and display formulas render as native MathML', all.length === 6 && nsOk, all.length + ' math nodes');
      var box = document.querySelector('.ca-sessinsp .ca-md .ca-md-math-block');
      var displayMath = box && box.querySelector('math');
      check('display math sits in .ca-md-math-block with display="block"', !!displayMath && displayMath.getAttribute('display') === 'block', displayMath && displayMath.getAttribute('display'));
      var reply = box.closest('.ca-thread-agent');
      check('the reply is no wider than the thread', reply.scrollWidth <= reply.clientWidth + 1, reply.scrollWidth + ' > ' + reply.clientWidth);
      var text = reply.textContent;
      check('currency and shell variables stay plain text', text.indexOf('costs $5 to $10 (about $5-$10)') >= 0 && text.indexOf('$HOME/$USER or ${foo}/${bar}') >= 0, text);
      var codes = Array.prototype.slice.call(reply.querySelectorAll('code.ca-ic')).map(function (c) { return c.textContent; });
      check('code spans keep their raw $ delimiters', codes.join('|') === '$n$|$n - 1$', codes.join('|'));
      // In a narrow container, a wide display equation scrolls sideways without widening the reply.
      reply.style.width = '240px';
      check('narrowed, a wide display equation scrolls sideways inside its block', box.scrollWidth > box.clientWidth + 1 && getComputedStyle(box).overflowX === 'auto', box.scrollWidth + ' in ' + box.clientWidth);
      check('without widening the reply', reply.scrollWidth <= reply.clientWidth + 1, reply.scrollWidth + ' > ' + reply.clientWidth);
      reply.style.width = '';
    })
    .then(done)
    .catch(stopped);
})();
