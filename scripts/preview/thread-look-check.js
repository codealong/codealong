// Checks how a conversation sets your prompts apart from code (thread-look-init.js's stand-in):
// your prompts sit at the right, as wide as what they say, with when they were under them at the
// right, where a reply's is at the left; the one pinned over the top goes across it; a code block is outlined, not in your prompts' tint, and in its language's colors (a
// diff's added and removed lines too), one with no language plain; the commands you ran, short
// and long, keep their words clear of their Copy and Run; a table in a prompt wider than the
// conversation scrolls in its box rather than pushing the conversation sideways or its prompt
// into the room at its left.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/thread-look-init.js scripts/preview.sh sessions '' scripts/preview/thread-look-check.js
(function () {
  var thread = function () { return q('.ca-sessinsp .ca-thread'); };
  var box = function (el) { return el.getBoundingClientRect(); };
  /** The thread's content box: where its rows lie, between its paddings. */
  var room = function () {
    var el = thread();
    var r = box(el);
    var cs = getComputedStyle(el);
    return { left: r.left + parseFloat(cs.paddingLeft), right: r.left + el.clientWidth - parseFloat(cs.paddingRight) };
  };
  /** The code block whose words have `text`. */
  var block = function (text) { return all('.ca-sessinsp .ca-codeblock').filter(function (b) { return b.querySelector('pre').textContent.indexOf(text) >= 0; })[0]; };
  var tones = function (b) { return all('[class^="ca-syn-"]', b).map(function (s) { return s.className; }); };

  until(function () { return window.__threadLook && thread(); }, 40000, 'the stand-in conversation, colored')
    .then(function () { return until(function () { return q('.ca-sessinsp .ca-thread-pinned'); }, 5000, 'the prompt pinned over the top'); })
    .then(function () {
      var r = room();
      var prompts = all('.ca-sessinsp .ca-thread-said.is-you > .ca-thread-you');
      var short = prompts.filter(function (p) { return /^Go ahead/.test(p.textContent); })[0];
      check('there are prompts', prompts.length >= 3, String(prompts.length));
      check('each sits at the right', prompts.every(function (p) { return Math.abs(box(p).right - r.right) < 1.5; }), prompts.map(function (p) { return Math.round(r.right - box(p).right); }).join(','));
      check('a short one is as wide as what it says, not the whole row', short && box(short).width < (r.right - r.left) * 0.75, short ? Math.round(box(short).width) + ' of ' + Math.round(r.right - r.left) : 'none');
      check('a long one leaves room at its left', prompts.every(function (p) { return box(p).left - r.left >= 23; }), prompts.map(function (p) { return Math.round(box(p).left - r.left); }).join(','));

      // When each was, under it: at the right under yours, at the left under the agent's.
      var times = function (kind) { return all('.ca-sessinsp .ca-thread-said.is-' + kind + ' > .ca-thread-meta > .ca-meta'); };
      check('a prompt’s time is at the right', times('you').length > 0 && times('you').every(function (t) { return Math.abs(box(t).right - r.right) < 1.5; }), times('you').map(function (t) { return Math.round(r.right - box(t).right); }).join(','));
      check('a reply’s time is at the left', times('agent').length > 0 && times('agent').every(function (t) { return Math.abs(box(t).left - r.left) < 1.5; }), times('agent').map(function (t) { return Math.round(box(t).left - r.left); }).join(','));

      var pinned = q('.ca-sessinsp .ca-thread-pinned');
      check('the pinned prompt goes across the top', Math.abs(box(pinned).right - r.right) < 1.5 && Math.abs(box(pinned).left - r.left) < 1.5, Math.round(box(pinned).left - r.left) + '…' + Math.round(r.right - box(pinned).right));

      var ts = block('export function itemAt');
      var pre = ts && ts.querySelector('pre');
      var cs = pre && getComputedStyle(pre);
      var tint = getComputedStyle(prompts[0]).backgroundColor;
      check('a code block is outlined', cs && cs.borderTopWidth === '1px' && cs.borderTopStyle === 'solid', cs && cs.borderTopWidth + ' ' + cs.borderTopStyle);
      check('not in your prompts’ tint', cs && cs.backgroundColor !== tint, cs && cs.backgroundColor + ' / ' + tint);
      check('TypeScript is in its colors', ts && tones(ts).indexOf('ca-syn-keyword') >= 0 && tones(ts).indexOf('ca-syn-comment') >= 0, ts ? tones(ts).join(' ') : 'no block');
      check('its words are its code’s, as written', pre && pre.textContent.indexOf("return { text, children: [] }; // nothing under it is kept") >= 0, pre && pre.textContent);
      var rust = block('fn item_at');
      check('Rust is in its colors', rust && tones(rust).indexOf('ca-syn-keyword') >= 0, rust ? tones(rust).join(' ') : 'no block');
      var diff = block('@@ -12,2');
      var removed = diff && all('.ca-syn-keyword', diff).map(function (s) { return s.textContent; });
      var added = diff && all('.ca-syn-tag', diff).map(function (s) { return s.textContent; });
      check('a diff’s removed lines are red, its added ones green', removed && /^-/.test(removed[0]) && added && added.length === 2 && added.every(function (a) { return /^\+/.test(a); }), diff ? JSON.stringify([removed, added]) : 'no block');

      var plain = block('Duration  1.2s');
      check('a block with no language is plain', plain && tones(plain).length === 0 && /Tests {2}40 passed/.test(plain.textContent), plain ? tones(plain).join(' ') : 'no block');

      // Each command you ran, and what it printed: its words clear of its Copy and Run.
      var covered = [];
      var buttons = 0;
      ['! ls', '! npm test', '! git status --short'].forEach(function (said) {
        var ran = all('.ca-sessinsp .ca-thread-ran').filter(function (el) { return el.querySelector('pre').textContent === said; })[0];
        if (!ran) return covered.push(said + ': not shown');
        all('.ca-codeblock', ran).forEach(function (cb) {
          var words = document.createRange();
          words.selectNodeContents(cb.querySelector('pre'));
          var tools = cb.querySelector('.ca-codeblock-tools');
          buttons = Math.max(buttons, tools.children.length);
          var over = words.getBoundingClientRect().right - box(tools).left;
          if (over > 0) covered.push(cb.querySelector('pre').textContent.split('\n')[0] + ' by ' + Math.round(over) + 'px');
        });
      });
      check('the commands you ran are clear of their Copy and Run', covered.length === 0, covered.join('; '));
      check('with both buttons there', buttons === 2, buttons + ' buttons');

      var table = q('.ca-sessinsp .ca-thread-you .ca-md-table');
      check('a wide table in a prompt scrolls in its box', table && table.scrollWidth > table.clientWidth, table ? table.scrollWidth + ' in ' + table.clientWidth : 'no table');
      check('and the conversation doesn’t scroll sideways', thread().scrollWidth <= thread().clientWidth, thread().scrollWidth + ' in ' + thread().clientWidth);
      var wide = table && table.closest('.ca-thread-said');
      var inset = wide && box(wide).left + parseFloat(getComputedStyle(wide).paddingLeft);
      check('nor into its prompt’s room at the left', wide && box(table.closest('.ca-thread-you')).left >= inset - 0.5, wide ? Math.round(inset - box(table.closest('.ca-thread-you')).left) + 'px into it' : 'no table');
      done();
    })
    .catch(stopped);
})();
