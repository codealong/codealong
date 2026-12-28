// Checks the todos that wait on you in the bar docked in the notch (NotchTodo.tsx, TodoCard.tsx,
// bar.ts `notchRows`): a todo due counts beside the camera with a calendar and has its pill, and
// the ready ones a pill of their own that the closed count leaves out; the due count opens the
// notch on the todo's card, with the strip's todo actions and keys, the todo as its panel shows
// it and the box at its foot, the strip counting the ready todos apart from what waits; ⌘⏎ in the
// box starts a session on it in its worktree, told the todo, linked to it, and the notch goes on
// to the ready todo; and ⇧⌘E marks that one done.
// @fixture-run: PREVIEW_TODOS=scripts/preview/todos-sample.json PREVIEW_SIZE=1512,980 PREVIEW_WAIT=90000 scripts/preview.sh notch '' scripts/preview/notch-todo-check.js
// @fixture-run: PREVIEW_PLATFORM=linux PREVIEW_TODOS=scripts/preview/todos-sample.json PREVIEW_SIZE=1512,980 PREVIEW_WAIT=90000 scripts/preview.sh notch '' scripts/preview/notch-todo-check.js
(function () {
  var calls = sent;
  var notch = function () { return document.querySelector('.ca-notch'); };
  var shape = function () { return document.querySelector('.ca-notch-shape'); };
  var is = function (state) { return notch() && notch().classList.contains('is-' + state); };
  var key = function (init) { (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  // ⌘ is Ctrl on Linux and Windows (platform.ts), which say their keys in words.
  var mac = !window.__CODEALONG_PLATFORM__;
  var cmd = mac ? { metaKey: true } : { ctrlKey: true };
  // A button's words, without its keys (SessionPanel.tsx `Hotkey`: its words are its plain span).
  var words = function (b) { var w = b.querySelector(':scope > span:not([class])'); return w ? w.textContent.trim() : ''; };
  var enter = function () { shape().dispatchEvent(new PointerEvent('pointerover', { bubbles: true })); };
  var cardTitle = function () { var t = document.querySelector('.ca-notch-session .ca-todocard .ca-todoinsp-title'); return t ? t.value.trim() : ''; };
  var shows = function (todo) { return function () { return is('session') && !!document.querySelector('.ca-notch-session .ca-todocard') && cardTitle().indexOf(todo.title.slice(0, 20)) >= 0; }; };

  var json = function (url) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', url, false);
    xhr.send();
    return JSON.parse(xhr.responseText);
  };
  // The sample todo linked to a worktree is due today; another, linked to none, is ready.
  var sample = json('./todos-fixture.json').todos;
  var due = sample.filter(function (t) { return t.id === 't-sample4'; })[0];
  var ready = sample.filter(function (t) { return t.id === 't-sample3'; })[0];
  var d = new Date();
  var today = d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0') + '-' + String(d.getDate()).padStart(2, '0');
  var bar = function (t, since, order, day) { return { id: t.id, title: t.title, project: t.project || '', callsign: null, due: day || null, since: since, order: order }; };
  var f = json('./bar-feed.json');
  var feed = Object.assign({}, f, { loading: false, items: [], recent: [], snoozed: [], reviews: [], due: [bar(due, new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime(), 4, today)], todos: [bar(ready, 1, 3)] });
  // The worktree the due todo is linked to, as the board has it: the fixture names it `$lane:2`.
  var linked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd) {
    var p = real.apply(this, arguments);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      b.todos = b.todos.map(function (t) { return t.id === due.id ? Object.assign({}, t, { due: today }) : t; });
      linked = (b.todos.filter(function (t) { return t.id === due.id; })[0] || { worktrees: [] }).worktrees[0] || null;
      return b;
    });
  };

  say('notch todo check: waiting for it');
  until(function () { return notch() && calls('notch_shape').length > 0; }, 15000, 'the notch')
    .then(function () {
      check('has a due todo and a ready one to try', !!due && !!ready && (due.worktrees || []).length > 0);
      window.__emit('bar-feed', feed);
      // The feed the bar read first is this Mac's own; the count is this one's once it's 1.
      return until(function () { var c = document.querySelector('.ca-notch-count.is-due'); return c && c.textContent.trim() === '1' && c; }, 3000, 'the due count beside the camera');
    })
    .then(function (count) {
      check('the closed notch counts the todo due, with its calendar, and not the ready one', /1/.test(count.textContent) && count.title === '1 due' && !!document.querySelector('.ca-notch-side.is-left .ca-line-ahead .is-due svg'), count.outerHTML.slice(0, 160));
      enter();
      return until(function () { return is('line') && document.querySelector('.ca-notch-body .ca-line-bead.is-due'); }, 3000, 'its line');
    })
    .then(function () { return wait(400); })
    .then(function () {
      var words = document.querySelector('.ca-notch-body .ca-line-kind.is-due .ca-line-words').textContent.trim();
      var readyCount = document.querySelector('.ca-notch-side.is-right .ca-hud-aside.is-ready');
      check('the todo due is on the line, and the ready one counted beside the camera', words === '1 due' && !!readyCount && readyCount.textContent.trim() === '1', words + ' / ' + (readyCount && readyCount.textContent));
      document.querySelector('.ca-notch-body .ca-line-bead.is-due').click();
      return until(shows(due), 5000, 'the due todo’s card');
    })
    .then(function () { return wait(800); })
    .then(function () {
      check('a click on it opens the notch on the todo’s card', is('session') && is('open'));
      check('it is marked on the line', document.querySelector('.ca-notch-body .ca-line-bead.is-due').classList.contains('is-shown'));
      var buttons = Array.prototype.slice.call(document.querySelectorAll('.ca-notch-session .ca-hotkeys .ca-hotkey:not(.is-more)'));
      var labels = buttons.map(function (b) { return b.textContent; });
      check('the head has the todo’s actions', actionsIn(q('.ca-notch-session')).map(actionWords).filter(Boolean).join('|') === 'Done|Snooze|Due…|Start|Back|Next', labels.join('|'));
      check('each with its key, as the platform says it', !mac || labels.join('|') === 'Done⇧⌘E|Snooze⌃⌘1–7|Due…|Start⌘⏎|Back⌃-|Next⌘]|', labels.join('|'));
      var note = (q('.ca-notch-session .ca-reply-queue-note') || {}).textContent || '';
      check('the strip says the ready todo is next, apart from what waits', /^1 ready todo · next: /.test(note), note);
      check('the card has the todo as its panel shows it', !!document.querySelector('.ca-notch-session .ca-todocard .ca-todoinsp'));
      var box = q('.ca-notch-session .ca-todocard-box textarea');
      check('and a box at its foot to start it from', !!box);
      type(box, 'Keep it short.');
      box.focus();
      return wait(200).then(function () {
        key(Object.assign({ key: 'Enter' }, cmd));
        return until(function () { return calls('start_session').length > 0; }, 3000, 'the start');
      });
    })
    .then(function () {
      var spec = last('start_session').spec;
      check('⌘⏎ starts a session on it in its worktree, linked to it', !!linked && spec.laneId === linked && spec.todos.join() === due.id && !!spec.account && !!spec.place, JSON.stringify({ lane: spec.laneId, todos: spec.todos, account: spec.account, place: spec.place }));
      check('told the todo, then what was written', spec.prompt.indexOf(due.title) >= 0 && /Keep it short\.$/.test(spec.prompt), spec.prompt.slice(-80));
      return until(shows(ready), 4000, 'on to the ready todo');
    })
    .then(function () {
      check('and the notch goes on to the ready todo', true);
      check('one linked to no worktree says Start asks where', !!q('.ca-notch-session .ca-todocard-nowhere') && !q('.ca-notch-session .ca-todocard-box'));
      var before = calls('todo_op').length;
      key(Object.assign({ key: 'E', code: 'KeyE', shiftKey: true }, cmd));
      return until(function () { return calls('todo_op').length > before; }, 3000, '⇧⌘E').then(function () {
        var op = last('todo_op').op;
        check('⇧⌘E marks it done', op.op === 'update' && op.id === ready.id && op.patch.status === 'done', JSON.stringify(op));
      });
    })
    .then(done)
    .catch(stopped);
})();
