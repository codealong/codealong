// Checks that Sessions' rows change places without a jump (ListGlide.tsx, heldOrder.ts,
// useCalm.ts). A push that puts a session under another heading slides its row and the ones that
// make way, each from where it was; a push that moves nothing, and a search, slide none. With the
// list scrolled, what's in view stays where it is as a session comes in above. While the pointer
// moves over the list the order waits, the row saying what it does meanwhile, and comes once the
// pointer rests. A working row's words change at a readable pace, and what it asks you shows at
// once. A heading opened at the top of a scrolled list stays there. Slides last long enough here
// for a busy machine to see one under way (`--dur-base`).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/list-glide-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark PREVIEW_GLASS=1 scripts/preview.sh sessions '' scripts/preview/list-glide-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  var N = 60;
  // How long each slide was asked to last, as the build has it.
  var lasted = [];
  var animate = Element.prototype.animate;
  Element.prototype.animate = function (frames, timing) {
    if (this.matches('.ca-lane, .ca-bay')) lasted.push(timing.duration);
    return animate.call(this, frames, timing);
  };
  var boardNow = null;
  var ids = [];
  var real = window.__TAURI_INTERNALS__.invoke;
  var t0 = Date.now();
  // Sixty sessions of one worktree, all working, since one after another; nothing else listed.
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      var home = b.lanes.filter(function (l) { return !l.hidden && !l.device && l.sessions.some(function (s) { return !s.visitor && !s.archived; }); })[0];
      var like = home.sessions.filter(function (s) { return !s.visitor && !s.archived; })[0];
      b.lanes.forEach(function (l) { l.sessions = []; });
      b.pinned = [];
      b.bots = [];
      b.sides = {};
      for (var i = 0; i < N; i++) {
        var key = 'claude:claude:glide-' + i;
        ids.push('row-' + home.id + '::' + key);
        home.sessions.push(Object.assign({}, like, { key: key, title: 'Glide ' + i, status: 'working', statusSince: t0 - 3600e3 + i * 1000, lastPromptAt: t0 - 3600e3, lastActivity: t0 - 60e3, detail: 'Read a.rs', live: true, asks: false, helper: undefined, origin: undefined, orchestrator: undefined, bot: undefined, snoozedUntil: undefined, raised: undefined, aside: undefined, waitingHelpers: undefined, stalledSince: null, headless: undefined, reading: undefined, archived: false }));
      }
      boardNow = b;
      return b;
    });
  };
  var push = function (i, change) {
    var b = JSON.parse(JSON.stringify(boardNow));
    b.generatedAt = Date.now();
    if (i !== null) b.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === 'claude:claude:glide-' + i) Object.assign(s, change); }); });
    boardNow = b;
    window.__emit('board', b);
  };
  var row = function (i) { return document.getElementById(ids[i]); };
  var body = function () { return q('.ca-board-body'); };
  var order = function () { return all('.ca-sessionlist .ca-lane').map(function (r) { return r.id.replace(/^.*glide-/, ''); }).join(' '); };
  var words = function (i) { return q('.ca-agentline-detail', row(i)).textContent; };
  // What's sliding or fading in, by its row's number.
  var moving = function () {
    return document.getAnimations().filter(function (a) { return a.effect && a.effect.target && a.effect.target.matches('.ca-lane, .ca-bay') && !a.transitionProperty; });
  };
  var numbers = function (list) { return list.map(function (a) { return a.effect.target.id.replace(/^.*glide-/, ''); }); };
  var stop = function () { moving().forEach(function (a) { a.finish(); }); };
  var topOf = function (i) { return Math.round(row(i).getBoundingClientRect().top - body().getBoundingClientRect().top); };
  var overList = function () { body().dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 300, clientY: 200 })); };
  var first = Array.from({ length: N }, function (_, i) { return i; }).join(' ');

  until(function () { return ids.length === N && row(N - 1); }, 20000, 'the sessions')
    .then(function () {
      check('they start in the order they began to work', order() === first, order());
      check('a list that just opened slides nothing', moving().length === 0, numbers(moving()).join(' '));
      push(3, { detail: 'Read b.rs' });
      return wait(150);
    })
    .then(function () {
      check('a push that moves nothing slides nothing', lasted.length === 0, lasted.join(' '));
      push(1, { statusSince: t0 - 3600e3 + 90 * 1000, status: 'unread' });
      return until(function () { return order().indexOf('1 ') === 0; }, 3000, 'the turn that ended');
    })
    .then(function () {
      check('a slide lasts long enough to see, and no longer', lasted.length > 0 && lasted.every(function (ms) { return ms >= 100 && ms <= 400; }), lasted.slice(0, 3).join(' '));
      push(1, { statusSince: t0 - 3600e3 + 1000, status: 'working' });
      return until(function () { return order() === first; }, 3000, 'the first order again');
    })
    .then(function () {
      document.documentElement.style.setProperty('--dur-base', '60s');
      stop();
      push(3, { status: 'needs', statusSince: Date.now(), detail: 'Asks you · Bash: npm test' });
      return until(function () { return order().indexOf('3 ') === 0; }, 3000, 'the new order');
    })
    .then(function () {
      var now = numbers(moving());
      check('a session that needs you slides up to its new heading, and the ones above make way', now.indexOf('3') >= 0 && now.indexOf('0') >= 0, now.join(' '));
      var from = function (i) { var a = moving().filter(function (x) { return x.effect.target === row(i); })[0]; return a ? a.effect.getKeyframes()[0] : {}; };
      check('from where it was, over the ones that make way', /translateY\(\d/.test(from(3).transform) && +from(3).zIndex > +from(0).zIndex, JSON.stringify([from(3), from(0)]));
      check('what it asks shows at once', words(3).indexOf('npm test') >= 0, words(3));
      stop();
      // Scrolled, one comes in above.
      body().scrollTop = 600;
      return wait(100);
    })
    .then(function () {
      var seen = [26, 27, 28].map(topOf);
      window.__seen = seen;
      window.__at = body().scrollTop;
      push(12, { status: 'needs', statusSince: Date.now() });
      return until(function () { return order().indexOf('3 12 ') === 0; }, 3000, 'another at the top');
    })
    .then(function () {
      stop();
      var now = [26, 27, 28].map(topOf);
      check('it was scrolled', window.__at === 600, String(window.__at));
      check('what you scrolled to stays where it is as one comes in above', now.join() === window.__seen.join(), window.__seen.join() + ' > ' + now.join());
      body().scrollTop = 0;
      return wait(100);
    })
    .then(function () {
      overList();
      push(5, { status: 'needs', statusSince: Date.now(), detail: 'Asks you · Which region?' });
      // Moving all the while its words take to show.
      return until(function () { overList(); return words(5).indexOf('Which region') >= 0; }, 3000, 'its words');
    })
    .then(function () {
      check('while the pointer moves over the list the order waits, its row saying what it does', order().indexOf('3 12 0') === 0 && /needs/i.test(row(5).innerHTML), order());
      return until(function () { return order().indexOf('3 12 5 ') === 0; }, 3000, 'the order once it rests');
    })
    .then(function () {
      check('and comes once it rests', true);
      stop();
      // Words, at a pace.
      return wait(2100);
    })
    .then(function () {
      push(7, { detail: 'Edit one.rs' });
      return until(function () { return words(7) === 'Edit one.rs'; }, 1000, 'the first words');
    })
    .then(function () {
      push(7, { detail: 'Edit two.rs' });
      return wait(150);
    })
    .then(function () {
      push(7, { detail: 'Edit three.rs' });
      return wait(150);
    })
    .then(function () {
      check('a working row’s words stay long enough to read', words(7) === 'Edit one.rs', words(7));
      return until(function () { return words(7) === 'Edit three.rs'; }, 3000, 'the latest words');
    })
    .then(function () {
      check('and then are its latest', true);
      stop();
      // The heading of what's working, at the top of the view as it's folded and opened again.
      var head = heading('Working');
      body().scrollTop += head.getBoundingClientRect().top - body().getBoundingClientRect().top;
      window.__headAt = Math.round(head.getBoundingClientRect().top);
      window.__scrolled = body().scrollTop;
      q('.ca-bay-toggle', head).click();
      return until(function () { return !row(7); }, 3000, 'the heading folded');
    })
    .then(function () {
      stop();
      q('.ca-bay-toggle', heading('Working')).click();
      return until(function () { return row(7); }, 3000, 'the heading opened');
    })
    .then(function () {
      stop();
      var at = Math.round(heading('Working').getBoundingClientRect().top);
      check('a heading opened at the top of a scrolled list stays in view', window.__scrolled > 0 && at >= window.__headAt && at < body().getBoundingClientRect().bottom, window.__headAt + ' > ' + at + ' from ' + window.__scrolled);
      body().scrollTop = 0;
      // A search is another list: what it finds is just there.
      pressFind();
      return until(function () { return q('.ca-listfind input'); }, 3000, 'the filter');
    })
    .then(function () {
      type(q('.ca-listfind input'), 'Glide 1');
      return until(function () { return all('.ca-sessionlist .ca-lane').length < N; }, 3000, 'what it found');
    })
    .then(function () {
      check('a search slides nothing', moving().length === 0, numbers(moving()).join(' '));
    })
    .then(done)
    .catch(stopped);

  function heading(word) {
    return all('.ca-sessionlist .ca-bay').filter(function (h) { return h.textContent.indexOf(word) === 0; })[0];
  }
  function pressFind() {
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', code: 'KeyF', metaKey: true, altKey: true, bubbles: true, cancelable: true }));
  }
})();
