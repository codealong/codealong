// Checks the main window's Queue page (QueuePage.tsx, WaitingWork.tsx, queueView.ts) on the made-up
// Mac: what waits on you in one list, whatever kind it is, under its headings in the queue's order,
// the first of it shown beside the list, its head level with the list's. A row is on one line until
// View has it on two. ⌘] goes on through every
// kind, ⌃- and ⌃⇧- revisit those cards inside Queue, ↑ ↓ on the list show the row before or after and leave the
// keyboard there, ⏎ goes to its box, and a click on a row puts the cursor there. A suggested reply on
// a row is sent at a click, without showing the row, and one the engine turns down says so. ⇧⌘E
// marks the one shown done once, though the window has keys of its own. A PR and a todo show as their
// cards, the foot's counts lead to their views, ⇧⌘I comes back, ⌘= is
// the window's, not the card's as well, and another project is gone through from its own first. The
// gear shows the order on hover and opens Settings at Queue, ⏎ on it left to it, and
// the keyboard comes back to it.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-page-check.js
// @fixture-run: PREVIEW_PLATFORM=linux PREVIEW_WAIT=60000 scripts/preview.sh queue '' scripts/preview/queue-page-check.js
(function () {
  // Everything that waits, whichever project it's in.
  localStorage.setItem('codealong.project', 'All projects');
  var real = window.__TAURI_INTERNALS__.invoke;
  var REPLY = 'Yes, open the PR';
  var replies = null;
  var fails = null;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'send_to_session' && fails) {
      window.__calls.push([cmd, args]);
      return Promise.reject(fails);
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      // One whose reply asks you something, further down the list, has a reply suggested for it.
      b.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (!replies && s.status === 'needs' && s.asks && !s.raised && !s.stalledSince) replies = s.key;
          if (s.key === replies) s.suggestions = { replies: [REPLY, 'Not yet'], at: Date.now(), promptAt: s.lastPromptAt || 0 };
        });
      });
      return b;
    });
  };
  var linux = window.__CODEALONG_PLATFORM__ === 'linux';
  var cmdKey = function (init) { return Object.assign(linux ? { ctrlKey: true } : { metaKey: true }, init); };
  var list = function () { return q('.ca-queue .ca-board-list'); };
  var rows = function () { return all('.ca-queuerow'); };
  var row = function () { return q('.ca-queuerow.is-selected'); };
  var at = function () { return rows().indexOf(row()); };
  var name = function (r) { return r ? q('.ca-lane-headline', r).textContent.trim() : ''; };
  var headings = function () { return all('.ca-queue .ca-bay--section .ca-bay-toggle > span:first-of-type').map(function (h) { return h.textContent; }); };
  var title = function () { var t = q('.ca-waiting .ca-panelhead-name, .ca-waiting .ca-sessinsp-title'); return t ? t.textContent.trim() : ''; };
  var box = function () { return q('.ca-waiting .ca-composer textarea'); };
  var on = function (i) { return until(function () { return at() === i; }, 5000, 'row ' + i + ' to show'); };
  var step = function () { key(window, cmdKey({ key: ']', code: 'BracketRight' })); };
  var ofGroup = function (label) {
    var s = all('.ca-queue .ca-bayblock').filter(function (b) { return q('.ca-bay--section', b).textContent.indexOf(label) === 0; })[0];
    return s ? rows().indexOf(q('.ca-queuerow', s)) : -1;
  };
  var slim = function (on) { return rows().every(function (r) { return r.classList.contains('is-slim') === on; }); };
  var replyWidth = function () { return Math.round(q('.ca-queuerow-reply').getBoundingClientRect().width); };
  var view = function () { return q('.ca-queue .ca-viewmenu-btn'); };
  /** Picks how much a row says in View, and puts the menu away. */
  var pickRows = function (label) {
    view().click();
    return until(function () { return q('.ca-queue .ca-viewmenu-pop'); }, 3000, 'View’s menu').then(function (pop) {
      all('button', pop).filter(function (b) { return b.textContent === label; })[0].click();
      view().click();
      return until(function () { return !q('.ca-queue .ca-viewmenu-pop'); }, 3000, 'it to be put away');
    });
  };
  var settings = function () { return q('.ca-queue .ca-queue-settings'); };
  var sends = function () { return calls('send_to_session').length; };
  var before;

  say('queue page check: waiting for the list');
  until(function () { return rows().length > 5 && !!row() && !!title(); }, 20000, 'the list and the one shown')
    .then(function () {
      check('every kind that waits is in one list, in the queue’s order', headings().join(' | ') === 'Ahead of the rest | Needs you | Review requested | Ready to merge | Due | Your turn', headings().join(' | '));
      check('the first of it is shown', at() === 0 && title().indexOf(name(rows()[0])) >= 0, at() + ' ' + title());
      check('the sidebar counts them', q('.ca-side .ca-nav.is-active').textContent.indexOf(String(rows().length)) > 0, q('.ca-side .ca-nav.is-active').textContent);
      var a = q('.ca-queue .ca-listtitle > span').getBoundingClientRect();
      var b = q('.ca-waiting .ca-panelhead-name > :is(h2, h3)').getBoundingClientRect();
      check('its name is level with the list’s', Math.abs(a.top - b.top) <= 1, a.top + ' ' + b.top);
      check('each row is on one line as it starts, with what it wants of you and its project at the end', slim(true) && rows().every(function (r) { return r.offsetHeight <= 34 && !!q('.ca-lane-detail', r).textContent && !!q('.ca-rowend-place', r); }), rows().map(function (r) { return r.offsetHeight; }).join(' '));
      check('a title is never cut while what it wants has room to give', rows().every(function (r) { var t = q('.ca-lane-headline', r); return t.scrollWidth <= t.clientWidth + 1 || q('.ca-lane-detail', r).clientWidth === 0; }));
      check('its project’s picture is in one column down the list, a reply suggested on a row or not', !!q('.ca-queuerow .ca-queuerow-reply') && rows().every(function (r) { return Math.abs(q('.ca-rowend-place', r).getBoundingClientRect().right - q('.ca-rowend-place', rows()[0]).getBoundingClientRect().right) <= 1; }), rows().map(function (r) { return Math.round(q('.ca-rowend-place', r).getBoundingClientRect().right); }).join(' '));
      check('no age runs over its column', rows().every(function (r) { var a = q('.ca-seg-age', r); return a.scrollWidth <= a.clientWidth && a.scrollHeight <= a.clientHeight; }), rows().map(function (r) { return q('.ca-seg-age', r).textContent; }).join(' | '));
      return pickRows('Two lines');
    })
    .then(function () { return until(function () { return slim(false); }, 3000, 'two lines a row'); })
    .then(function () {
      check('View has them on two, what each wants under it and where in words, and says so', rows().every(function (r) { return !!q('.ca-lane-line2 .ca-queuerow-wants', r).textContent; }) && /two lines/.test(view().textContent), view().textContent);
      check('one with no worktree says its project alone', !all('.ca-queuerow').some(function (r) { return /\/$/.test((q('.ca-queuerow-place', r) || {}).textContent || ''); }));
      var wide = replyWidth();
      q('.ca-queue').style.width = '460px';
      check('in a narrow list a suggested reply is cut before the title, on two lines too', wide > 104 && replyWidth() <= 104, wide + ' then ' + replyWidth());
      q('.ca-queue').style.width = '';
      return pickRows('One line');
    })
    .then(function () { return until(function () { return slim(true); }, 3000, 'one line again'); })
    .then(function () {
      check('and back on one', at() === 0 && view().textContent === '', at() + ' ' + view().textContent);
      check('the gear leaves the order to its tooltip and Settings', settings().textContent === '' && !!q('svg', settings()) && settings().title === 'Queue settings: Longest wait first' && settings().getAttribute('aria-label') === settings().title, settings().outerHTML);
      settings().focus();
      var enter = new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true });
      settings().dispatchEvent(enter);
      check('⏎ on it is its own', !enter.defaultPrevented && document.activeElement === settings(), document.activeElement && document.activeElement.className);
      settings().click();
      return until(function () { return q('.ca-settings-pane h3'); }, 5000, 'Settings');
    })
    .then(function () {
      check('and opens Settings at Queue', q('.ca-settings-pane h3').textContent === 'Queue', q('.ca-settings-pane h3').textContent);
      key(document.activeElement, { key: 'Escape', code: 'Escape' });
      return until(function () { return !q('.ca-settings-pane'); }, 3000, 'Settings to close');
    })
    .then(function () {
      check('which gives the keyboard back to it', document.activeElement === settings(), document.activeElement && document.activeElement.className);
      step();
      return on(1);
    })
    .then(function () {
      check('Next goes on to the row after it', title().indexOf(name(rows()[1])) >= 0, title());
      key(window, { key: '-', code: 'Minus', ctrlKey: !linux, altKey: linux });
      return on(0);
    })
    .then(function () {
      check('Back shows the previous Queue card', title().indexOf(name(rows()[0])) >= 0, title());
      key(window, { key: '_', code: 'Minus', shiftKey: true, ctrlKey: !linux, altKey: linux });
      return on(1);
    })
    .then(function () {
      check('Forward returns to the same row in Queue', title().indexOf(name(rows()[1])) >= 0, title());
      list().focus();
      key(list(), { key: 'ArrowDown' });
      return on(2);
    })
    .then(function () { return until(function () { return title().indexOf(name(rows()[2])) >= 0; }, 3000, 'its card'); })
    .then(function () { return wait(150); })
    .then(function () {
      check('↓ on the list shows the next, the keyboard staying on the list', document.activeElement === list(), document.activeElement && document.activeElement.className);
      key(list(), { key: 'ArrowUp' });
      return on(1);
    })
    .then(function () { return until(box, 3000, 'its box'); })
    .then(function () {
      key(list(), { key: 'Enter' });
      return until(function () { return document.activeElement === box(); }, 3000, '⏎ to go to its box').then(function () { check('⏎ goes to its box', true); });
    })
    .then(function () {
      // The reply suggested on a row that isn't shown.
      var pill = q('.ca-queuerow-reply');
      check('a row has the reply suggested for it', !!pill && pill.textContent === REPLY, pill && pill.textContent);
      if (row().contains(pill)) step();
      return until(function () { return !!row() && !row().contains(pill); }, 3000, 'another row to show');
    })
    .then(function () {
      before = name(row());
      fails = 'Its terminal is gone.';
      q('.ca-queuerow-reply').click();
      return until(function () { return /Didn’t send to/.test(q('.ca-waiting').textContent); }, 3000, 'why it didn’t go');
    })
    .then(function () {
      check('one that didn’t go says why, over the one shown', name(row()) === before, name(row()));
      fails = null;
      return until(function () { return q('.ca-queuerow-reply'); }, 5000, 'its row back');
    })
    .then(function () {
      var n = sends();
      q('.ca-queuerow-reply').click();
      return until(function () { return sends() > n; }, 3000, 'the reply to be sent').then(function () {
        var sent = last('send_to_session');
        check('a click sends it to its session, and what’s shown stays', sent.key === replies && sent.text === REPLY && name(row()) === before, JSON.stringify(sent) + ' ' + name(row()));
      });
    })
    .then(function () {
      var i = ofGroup('Your turn');
      rows()[i].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      // As a real press does once its handlers have run: the list takes the keyboard.
      list().focus();
      return on(i).then(function () { return until(function () { return !!box() && document.activeElement === box(); }, 3000, 'the cursor in its box'); });
    })
    .then(function () {
      check('a click on a row shows it, with the cursor in its box', true);
      before = name(row());
      key(box(), cmdKey({ key: 'E', code: 'KeyE', shiftKey: true }));
      return until(function () { return calls('session_done').length > 0 && name(row()) !== before; }, 5000, 'it to be marked done');
    })
    .then(function () { return wait(200); })
    .then(function () {
      check('⇧⌘E marks the one shown done, once, and goes on', calls('session_done').length === 1, String(calls('session_done').length));
      var i = ofGroup('Review requested');
      before = name(rows()[i]);
      rows()[i].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return until(function () { return !!q('.ca-waiting .ca-prreview-body') && title().indexOf(before) >= 0; }, 5000, 'the PR’s card');
    })
    .then(function () {
      check('a PR shows as its card', true);
      step();
      return until(function () { return name(row()) !== before; }, 5000, 'the next card');
    })
    .then(function () {
      q('.ca-histnav [aria-label="Back"]').click();
      return until(function () { return !!q('.ca-waiting .ca-prreview-body') && name(row()) === before; }, 5000, 'Back to the PR in Queue');
    })
    .then(function () {
      check('Back returns to the review in Queue', true);
      var i = ofGroup('Due');
      rows()[i].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return on(i);
    })
    .then(function () {
      check('and a due todo as its', !!q('.ca-waiting .ca-todocard'), q('.ca-waiting').className);
      step();
      return until(function () { return at() !== ofGroup('Due'); }, 5000, 'past the due todo');
    })
    .then(function () {
      q('.ca-histnav [aria-label="Back"]').click();
      return on(ofGroup('Due'));
    })
    .then(function () {
      check('Back returns to the due todo in Queue', !!q('.ca-waiting .ca-todocard'));
      all('.ca-queue-foot button').filter(function (b) { return /todos? ready/.test(b.textContent); })[0].click();
      return until(function () { return !q('.ca-queue') && !!q('.ca-board[aria-label="Todo"]'); }, 5000, 'Todo');
    })
    .then(function () {
      check('the foot’s count of todos leads to Todo', true);
      key(window, cmdKey({ key: 'I', code: 'KeyI', shiftKey: true }));
      return until(function () { return !!q('.ca-queue') && !!row(); }, 5000, 'Queue again');
    })
    .then(function () { return until(function () { return !!title(); }, 5000, 'its card'); })
    .then(function () {
      check('⇧⌘I comes back to Queue', true);
      key(window, cmdKey({ key: '=', code: 'Equal' }));
      return wait(300);
    })
    .then(function () { check('⌘= zooms the window once, its card leaving it to the window', calls('zoom').length === 1, String(calls('zoom').length)); })
    .then(function () {
      // Another project: its own first, not the card of the one before.
      before = title();
      key(window, { key: '2', code: 'Digit2', metaKey: !linux, ctrlKey: linux, altKey: true });
      return until(function () { return !!row() && at() === 0 && title().indexOf(name(row())) >= 0 && title() !== before; }, 5000, 'the project’s own first').then(function () { check('switching projects goes to that project’s first', true); }, function () { check('switching projects goes to that project’s first', false, title() + ' ' + at()); });
    })
    .then(done, stopped);
})();
