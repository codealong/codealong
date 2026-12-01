// Checks minimizing the questions a session asks (SessionReply.tsx `AsksHead`): the button at the
// box's head leaves the head alone, saying the question showing on one line and how many more
// there are, and gives the room to the conversation above; a click on the question (or ⌘⏎, where
// ⌘⏎ answers) shows the box again with your picks and the question you were on, and answers
// nothing. The conversation has no line for the call the box shows, minimized or not: the box
// stands in its place at the conversation's end (questionsBox.ts), and where the conversation
// hasn't the call yet, no line of the session's excerpt says it there instead; the line of another
// call it waits on at the same time shows, and opens its own. In the main window the box stays
// minimized as you go to another session and back, and the next call it waits on shows whole
// though it asks the same. ⌘⏎ is Ctrl+Enter on Linux.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/questions-minimize-check.js
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh waiting '' scripts/preview/questions-minimize-check.js
// @fixture-run: PREVIEW_WAIT=30000 PREVIEW_PLATFORM=linux scripts/preview.sh waiting '' scripts/preview/questions-minimize-check.js
// As PREVIEW_INIT (with PREVIEW_NAME=questions-minimized) it leaves the box minimized, for a
// screenshot.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var linux = window.__CODEALONG_PLATFORM__ === 'linux' || /\bLinux\b/.test(navigator.userAgent);
  var picked = null;
  var other = null;
  var pending = {
    id: 'ask-12',
    label: 'Asks you · Which color do you prefer?',
    input: null,
    cannot: null,
    questions: [
      { question: 'Which color do you prefer?', header: 'Color', options: [{ label: 'Red', description: 'The color red' }, { label: 'Blue' }] },
      { question: 'Which days suit you for the review, given the release goes out on Thursday and the notes need a day?', header: 'Days', options: [{ label: 'Mon' }, { label: 'Tue' }, { label: 'Wed' }], multiSelect: true },
    ],
  };
  // The call its conversation ends on, which the box shows until it waits on another too.
  var latest = pending.questions;
  // Whether the conversation has the call yet: Claude Code writes a question to its record only
  // once it's answered.
  var written = true;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_pending' && picked && (args || {}).key === picked.key) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(pending);
    }
    // Its conversation ends on the call it waits on.
    if (cmd === 'session_page' && picked && (args || {}).key === picked.key) {
      window.__calls.push([cmd, args, options]);
      var at = Date.now() - 10 * 60e3;
      var item = function (n, kind, text, extra) { return Object.assign({ at: at + n * 60e3, kind: kind, text: text, failed: false, cursor: n, n: 0 }, extra || {}); };
      var items = [item(0, 'you', 'Set up the review'), item(1, 'agent', 'Two things to settle first.')];
      if (written) items.push(item(2, 'tool', 'AskUserQuestion', { id: 'toolu_wait', input: '{ "questions": [] }', questions: latest }));
      return Promise.resolve({ before: null, after: items.length, items: items });
    }
    if (cmd === 'session_answer') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve('Answered.');
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          if (l.hidden || s.visitor || s.archived) return;
          if (picked && picked.key !== s.key) {
            if (!other) other = { key: s.key, lane: l.id };
            return;
          }
          s.status = 'needs';
          s.statusSince = Date.now() - 60e3;
          s.asks = false;
          s.hosted = false;
          s.excerpt = pending.label;
          picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var rowOf = function (it) { return it && document.getElementById('row-' + it.lane + '::' + it.key); };
  // The board's first other session can be one the list leaves out (a helper, say): then any other
  // session it lists.
  var otherRow = function () {
    return rowOf(other) || all('[id^="row-"]').filter(function (r) { return r.id.indexOf('::') > 0 && r !== rowOf(picked); })[0] || null;
  };
  var choose = function (it) {
    var row = it === other ? otherRow() : rowOf(it);
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    row.click();
  };
  var box = function () { return q('.ca-composer.is-questions'); };
  var fold = function () { return q('.ca-approval-fold', box()); };
  var folded = function () { return q('.ca-approval-folded', box()); };
  var thread = function () { return q('.ca-thread', box().parentElement); };
  // The conversation's line for the call it waits on, and its head.
  var line = function () { return q('.ca-thread-tool.is-asks', thread()); };
  var lineHead = function () { return q('.ca-thread-toolhead', line()); };
  var choice = function (text) {
    return all('.ca-question-choice', box()).filter(function (b) { return q('.ca-question-choice-label > span', b).textContent.trim() === text; })[0];
  };
  var on = function (b) { return !!b && b.getAttribute('aria-checked') === 'true'; };
  var showing = function () { var l = q('.ca-question .ca-approval-label', box()); return l ? l.textContent : ''; };
  var answered = function () { return calls('session_answer').length > 0; };
  // The main window lists the sessions; the waiting window shows the one that waits.
  var listed = false;
  var before = 0;

  say('questions minimize check: waiting for the questions');
  until(function () { return rowOf(picked) || (box() && q('.ca-question-choice', box())); }, 20000)
    .then(function () {
      listed = !!rowOf(picked);
      if (listed) choose(picked);
      return until(function () { return box() && choice('Red'); }, 5000, 'the questions');
    })
    .then(function () {
      choice('Red').click();
      return until(function () { return /Which days/.test(showing()); }, 2000, 'the second question');
    })
    .then(function () {
      choice('Tue').click();
      // While the box shows the questions, the conversation says them only there.
      check('no line for the call in the conversation', !line() && !q('.ca-questions', thread()), line() ? lineHead().textContent : 'none');
      check('the rest of the conversation shows', /Two things to settle first/.test(thread().textContent));
      before = thread().clientHeight;
      check('a button minimizes it', !!fold() && fold().getAttribute('aria-expanded') === 'true' && fold().getAttribute('aria-label') === 'Minimize');
      fold().click();
      return until(function () { return folded(); }, 2000, 'the box minimized');
    })
    .then(function () {
      check('only its head shows', !q('.ca-question-choice', box()) && !q('.ca-question-own', box()) && !q('.ca-composer-foot', box()) && !q('.ca-question-steps', box()));
      check('the head says the question showing', /Which days suit you/.test(folded().textContent) && folded().title === pending.questions[1].question, folded().textContent);
      check('and how many more', q('.ca-approval-folded-more', box()) && q('.ca-approval-folded-more', box()).textContent === '+1 more');
      var text = q('.ca-approval-folded-text', box());
      check('on one line', text.scrollHeight <= text.clientHeight + 1 && box().offsetHeight < 60, 'box ' + box().offsetHeight + 'px');
      check('the conversation takes the room', thread().clientHeight > before + 100, before + ' → ' + thread().clientHeight);
      check('the button shows it again', fold().getAttribute('aria-expanded') === 'false' && fold().getAttribute('aria-label') === 'Show the questions');
      // Minimized, the box's head still says the call, so the conversation has no line for it.
      check('minimized, still no line for it in the conversation', !line());
      if (window.__questions_minimized) return;
      return showAgain();
    })
    .then(done)
    .catch(stopped);

  // A click on the head (or ⌘⏎, where ⌘⏎ answers) shows the box again too.
  function showAgain() {
    // Where ⌘⏎ answers (the waiting window), minimized it shows the box again instead.
    if (listed) folded().click();
    else key(document.body, { key: 'Enter', code: 'Enter', metaKey: !linux, ctrlKey: linux });
    return until(function () { return !folded() && q('.ca-question-choice', box()); }, 2000, 'the box shown again').then(function () {
      check(listed ? 'a click on the question shows it again' : '⌘⏎ shows it again', true);
      check('on the question it was on', /Which days/.test(showing()), showing());
      check('with your picks', on(choice('Tue')) && !on(choice('Mon')) && !!q('.ca-question-steps button svg', box()));
      check('and answers nothing', !answered());
      if (!listed || !other) return;
      // Minimized, it stays so as you go to another session and back.
      fold().click();
      return until(function () { return folded(); }, 2000, 'minimized again')
        .then(function () {
          choose(other);
          return until(function () { return !box(); }, 3000, 'another session');
        })
        .then(function () {
          choose(picked);
          return until(function () { return box(); }, 5000, 'the session again');
        })
        .then(function () {
          check('back again, it stays minimized', !!folded() && !q('.ca-question-choice', box()));
          // Another call that asks the same, once this one's answered where it runs.
          pending = Object.assign({}, pending, { id: 'ask-13' });
          choose(other);
          return until(function () { return !box(); }, 3000, 'another session');
        })
        .then(function () {
          choose(picked);
          return until(function () { return box() && q('.ca-question-choice', box()); }, 5000, 'the next call');
        })
        .then(function () {
          check('the next call shows whole, though it asks the same', !folded());
          // Its question not in the conversation yet, the box says it alone still: the line of
          // the session's excerpt that ends the conversation in its place is left out too.
          written = false;
          choose(other);
          return until(function () { return !box(); }, 3000, 'another session');
        })
        .then(function () {
          choose(picked);
          return until(function () { return box() && q('.ca-question-choice', box()) && /Two things to settle first/.test(thread().textContent); }, 5000, 'the call not written yet');
        })
        .then(function () {
          check('with the call not in the conversation yet, no line says it there either', !line() && thread().textContent.indexOf('Which color do you prefer') < 0, line() ? line().textContent : 'none');
          written = true;
          // Waiting on two calls at once (a subagent's and its own), the box shows the one asked
          // first, and the conversation's line for the latest isn't the box's, though it asks the
          // same questions in the same words: their choices differ.
          pending = Object.assign({}, pending, { id: 'ask-14', questions: [{ question: latest[0].question, header: 'Color', options: [{ label: 'main' }, { label: 'next' }] }, latest[1]] });
          choose(other);
          return until(function () { return !box(); }, 3000, 'another session');
        })
        .then(function () {
          choose(picked);
          return until(function () { return box() && choice('main') && line(); }, 5000, 'the call asked first');
        })
        .then(function () {
          fold().click();
          return until(function () { return folded(); }, 2000, 'minimized');
        })
        .then(function () {
          check('another call’s line stays in the conversation', !!line() && /Color, Days/.test(lineHead().textContent), line() ? lineHead().textContent : 'none');
          lineHead().click();
          return until(function () { return q('.ca-questions', line()); }, 2000, 'its own questions');
        })
        .then(function () {
          check('it opens its own questions, and the box stays minimized', /Which color/.test(q('.ca-questions', line()).textContent) && !!folded());
        });
    });
  }
})();
