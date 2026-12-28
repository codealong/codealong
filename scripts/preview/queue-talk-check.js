// Checks a talk with your queue as the Queue page follows it (QueuePage.tsx, queueTalk.ts,
// CallActs.tsx): Talk, last in the list's head with View and the queue's settings beside it, opens the
// call window on all of the queue, or the project's that's shown; while it's on, the page shows the row
// the talk comes to, marked, and one you pick yourself takes the talk there, once; what it's about to
// do stands over the list's foot, its Cancel filling as its time goes and still while you speak, and
// Cancel and Now each go to the engine; and once it's over the page is as it was. PREVIEW_VOICE has
// voice on, without which there's no Talk.
// @fixture-run: PREVIEW_VOICE=1 PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-talk-check.js
// @fixture-run: PREVIEW_VOICE=1 PREVIEW_SCHEME=dark PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-talk-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  mockInvoke({ open_call: null, call_queue: null });
  var rows = function () { return all('.ca-queuerow'); };
  var keyOf = function (r) { return r.id.replace(/^ca-queue-/, ''); };
  var at = function () { return rows().indexOf(q('.ca-queuerow.is-selected')); };
  var talk = function () { return q('.ca-queue-talk'); };
  var acts = function () { return all('.ca-queue .ca-callact'); };
  var fill = function (act) { return q('.ca-callact-fill', act).getBoundingClientRect().width / q('.ca-callact-cancel', act).getBoundingClientRect().width; };
  var asks = function () { return calls('call_queue').map(function (c) { return c[1].ask; }); };
  var call = { with: 'queue', name: 'Your queue', bot: false, face: null, account: 'codex-northwind', audioGoesTo: 'OpenAI', id: 'c1', startedAt: Date.now() - 20e3, phase: 'listening', waitsFor: null, lines: [], ended: false, whyEnded: null };
  var tell = function (queue, over) { window.__emit('call', Object.assign({}, call, { queue: Object.assign({ at: null, title: '', left: 9, dealt: 0, acts: [], asked: [], opened: 0, open: null }, queue) }, over)); };
  var on = function (i, what) { return until(function () { return at() === i; }, 5000, what); };
  var act = function (over) { return Object.assign({ id: 'a1', label: 'Merge #409, Retry webhooks once', key: keyOf(rows()[3]), forMs: 8000, leftMs: 4000, held: true, at: Date.now() }, over); };

  until(function () { return rows().length > 5 && at() === 0 && !!talk(); }, 20000, 'the list, and Talk')
    .then(function () {
      check('Talk is at the list’s head, whole', talk().textContent.trim() === 'Talk' && talk().getBoundingClientRect().right <= q('.ca-queue').getBoundingClientRect().right, talk().textContent);
      var tools = all('.ca-queue .ca-listbar > :not(.ca-listtitle)').map(function (e) { return e.getBoundingClientRect(); });
      check('what’s before it is beside it, on its line, not in the middle', tools.length === 3 && tools.slice(1).every(function (r, i) { var gap = r.left - tools[i].right; return gap >= 0 && gap <= 12 && Math.abs((r.top + r.bottom) / 2 - (tools[i].top + tools[i].bottom) / 2) <= 1; }), tools.map(function (r) { return Math.round(r.left) + '–' + Math.round(r.right); }).join(' '));
      talk().click();
      return until(function () { return calls('open_call').length === 1; }, 3000, 'the call window');
    })
    .then(function () {
      check('it opens the call window on the whole queue', last('open_call').with === 'queue', JSON.stringify(last('open_call')));
      // A call with a session is none of this page's.
      window.__emit('call', Object.assign({}, call, { id: 'c0', with: 'claude:claude:s1' }));
      tell({ at: keyOf(rows()[3]), title: 'x' });
      return on(3, 'the row the talk is on');
    })
    // Its card is up, with whatever showing it asks for asked.
    .then(function () { return until(function () { return q('.ca-waiting').textContent.indexOf(q('.ca-lane-headline', rows()[3]).textContent.trim()) >= 0; }, 5000, 'its card'); })
    .then(function () {
      check('the page shows the row the talk comes to, marked', rows()[3].classList.contains('is-talking') && all('.ca-queuerow.is-talking').length === 1);
      check('Talk says it’s on', talk().textContent.trim() === 'Talking', talk().textContent);
      check('which isn’t told back to it', asks().length === 0, JSON.stringify(asks()));
      rows()[1].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return until(function () { return asks().length > 0; }, 3000, 'the talk to be taken there');
    })
    .then(function () {
      var ask = asks()[0];
      check('a row you pick takes the talk to it', ask.call === 'c1' && ask.show === keyOf(rows()[1]), JSON.stringify(ask));
      tell({ at: keyOf(rows()[1]), title: 'y' });
      return until(function () { return rows()[1].classList.contains('is-talking'); }, 3000, 'the talk there');
    })
    .then(function () {
      check('asked of it once', asks().length === 1 && at() === 1, JSON.stringify(asks()));
      tell({ at: keyOf(rows()[1]), title: 'y', acts: [act()] });
      return until(function () { return acts().length === 1; }, 3000, 'what it’s about to do');
    })
    .then(function () {
      var row = acts()[0].getBoundingClientRect();
      var foot = q('.ca-queue-foot').getBoundingClientRect();
      check('what it’s about to do stands over the list’s foot', row.bottom <= foot.top + 1 && /Merge #409/.test(acts()[0].textContent), row.bottom + ' ' + foot.top);
      var filled = fill(acts()[0]);
      check('Cancel is filled as far as its time has gone', Math.abs(filled - 0.5) < 0.03, String(filled));
      check('and stands still while you speak', getComputedStyle(q('.ca-callact-fill', acts()[0])).animationPlayState === 'paused');
    })
    .then(function () {
      tell({ at: keyOf(rows()[1]), title: 'y', acts: [act({ held: false, at: Date.now() })] });
      return until(function () { return acts().length === 1 && fill(acts()[0]) > 0.52; }, 5000, 'its time to go on');
    })
    .then(function () {
      check('then its time goes on', true);
      q('.ca-callact-cancel', acts()[0]).click();
      return until(function () { return asks().length === 2; }, 3000, 'Cancel');
    })
    .then(function () {
      check('Cancel stops it', asks()[1].cancel === 'a1' && !asks()[1].now && !asks()[1].show, JSON.stringify(asks()[1]));
      all('button', acts()[0]).filter(function (b) { return b.textContent === 'Now'; })[0].click();
      return until(function () { return asks().length === 3; }, 3000, 'Now');
    })
    .then(function () {
      check('Now has it done at once', asks()[2].now === 'a1' && !asks()[2].cancel, JSON.stringify(asks()[2]));
      talk().click();
      return until(function () { return calls('open_call').length === 2; }, 3000, 'its window again');
    })
    .then(function () {
      check('Talking brings its window up', last('open_call').with === 'queue');
      tell({ at: keyOf(rows()[1]) }, { ended: true, whyEnded: null });
      return until(function () { return talk().textContent.trim() === 'Talk'; }, 3000, 'it to be over');
    })
    .then(function () {
      check('over, nothing of it is left', acts().length === 0 && all('.ca-queuerow.is-talking').length === 0 && at() === 1);
      key(window, { key: '2', code: 'Digit2', metaKey: true, altKey: true });
      return until(function () { return at() === 0; }, 5000, 'another project');
    })
    .then(function () {
      talk().click();
      return until(function () { return calls('open_call').length === 3; }, 3000, 'the call window');
    })
    .then(function () {
      var project = localStorage.getItem('codealong.project');
      check('with a project shown, Talk is with that project’s', last('open_call').with === 'queue:' + project, JSON.stringify(last('open_call')) + ' ' + project);
    })
    .then(done, stopped);
})();
