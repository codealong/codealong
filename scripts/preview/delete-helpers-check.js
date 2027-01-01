// Checks Delete… on a session that has helpers (active unfinished, finished, archived, and
// non-deletable) in DeleteSessionDialog.tsx: every deletable helper starts ticked, Cancel keeps
// initial focus, unticking an unfinished helper adds it to keepHelpers and shows the note, and
// clicking Delete sends the exact deleteHelpers / keepHelpers lists to session_delete.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/delete-helpers-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/delete-helpers-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var now = Date.now();
  var plan = [
    { title: 'Ship the release', status: 'idle', harness: 'claude', account: 'claude', since: now - 10 * 60e3 },
    { title: 'Bump dependencies', status: 'working', harness: 'claude', account: 'claude', since: now - 4 * 60e3 },
    { title: 'Review the diff', status: 'idle', harness: 'codex', account: 'codex', since: now - 20 * 60e3 },
    { title: 'Polish styles', status: 'idle', harness: 'cursor', account: 'cursor', since: now - 25 * 60e3 },
  ];
  var picked = [];
  var archivedHelper = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_delete') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve({ done: true, message: 'Deleted “Ship the release”. Its 2 helpers are deleted too.', at: null });
    }
    if (cmd === 'archived_sessions' && args && args.query && args.query.helperParents && archivedHelper) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve({ items: [archivedHelper], total: 1, nextCursor: null });
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var seen = {};
      board.archivedCounts = Object.assign({ 'All projects': 1 }, board.archivedCounts || {});
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.helper && !picked.some(function (x) { return x.key === s.key; })) s.helper = undefined;
          if (l.hidden || l.device || s.visitor || s.archived || seen[s.key] || picked.length >= plan.length) return;
          seen[s.key] = true;
          var spec = plan[picked.length];
          s.status = spec.status;
          s.harness = spec.harness;
          s.account = spec.account;
          s.surface = 'cli';
          s.statusSince = spec.since;
          s.lastActivity = spec.since;
          s.title = spec.title;
          s.asks = false;
          s.live = spec.status === 'working';
          s.background = undefined;
          s.agents = [];
          s.bot = undefined;
          s.orchestrator = undefined;
          s.helper = picked.length === 0 ? undefined : { parent: picked[0].key, report: true, yours: false };
          picked.push({ key: s.key, lane: l.id });
          if (picked.length === 1 && !archivedHelper) {
            archivedHelper = {
              lane: Object.assign({}, l, { sessions: [] }),
              session: Object.assign({}, s, {
                key: 'claude:claude:archived-helper-1',
                id: 'archived-helper-1',
                shortId: 'archive',
                title: 'Check changelog',
                status: 'idle',
                archived: true,
                live: false,
                lastActivity: now - 40 * 60e3,
                helper: { parent: picked[0].key, report: false, yours: false },
              }),
            };
          }
        });
      });
      if (picked.length > 0) {
        board.schedules = (board.schedules || []).concat([{
          id: 's-delete-warn',
          name: 'Monday check-in',
          paused: false,
          when: { kind: 'time', rule: 'once 2027-01-04 9:00' },
          whenWords: 'Once 2027-01-04 9:00',
          onlyIf: '',
          run: { to: 'session', session: picked[0].key, folder: picked[0].lane, worktree: false, account: '', model: null, effort: null, place: null, prompt: 'Check in on the release.', freshAfter: '' },
          quiet: false,
          overlap: 'skip',
          catchUp: 'once',
          perDay: null,
          notes: false,
          createdAt: now - 3600e3,
          updatedAt: now - 3600e3,
          once: true,
          runs: [],
          asked: 0,
        }]);
      }
      return board;
    });
  };

  var row = function (i) { return document.getElementById('row-' + picked[i].lane + '::' + picked[i].key); };
  var dialog = function () { return document.querySelector('.ca-sessiondelete'); };
  var asked = function () { return window.__calls.filter(function (c) { return c[0] === 'session_delete'; }).map(function (c) { return c[1]; }); };
  var button = function (label) {
    var d = dialog();
    return d && Array.prototype.filter.call(d.querySelectorAll('button'), function (b) { return b.textContent.trim() === label; })[0];
  };
  var boxes = function () {
    var d = dialog();
    return d ? Array.prototype.slice.call(d.querySelectorAll('input[type="checkbox"]')) : [];
  };

  say('delete helpers check: waiting for the list');
  until(function () { return picked.length === plan.length && row(0); }, 20000)
    .then(function () { return wait(300); })
    .then(function () { return window.menuOf(row(0)); })
    .then(function () {
      var choose = window.menuItem('Delete…');
      check('Delete… is in the right-click menu', !!choose);
      if (choose) choose();
      return until(function () { return dialog() && boxes().length === 3 && document.activeElement === button('Cancel'); }, 5000, 'the delete dialog with 3 deletable helpers and Cancel focused');
    })
    .then(function () {
      var d = dialog();
      var titles = Array.prototype.map.call(d.querySelectorAll('.ca-donehelpers-title'), function (el) { return el.textContent; });
      var alert = d.querySelector('[role="alert"]');
      check('warns when an unfinished schedule sends to the session', !!alert && alert.textContent.indexOf('The schedule “Monday check-in” sends to this session.') >= 0, alert ? alert.textContent : 'no alert');
      check('lists active unfinished, finished, archived, and non-deletable helpers', titles.join('|') === 'Bump dependencies|Review the diff|Check changelog|Polish styles', titles.join('|'));
      check('every deletable helper starts ticked', boxes().every(function (b) { return b.checked; }));
      check('non-deletable helper says archived only', /archived only \(Cursor can’t delete\)/.test(d.textContent), d.textContent);
      check('Cancel keeps initial focus', document.activeElement === button('Cancel'), document.activeElement ? document.activeElement.textContent : 'none');
      check('submit button counts the session plus ticked helpers', !!button('Delete 4 sessions'), d.textContent);
      note('delete dialog with helpers ticked');
      boxes()[0].click();
      return until(function () { return !!button('Delete 3 sessions'); }, 3000, 'the count after unticking');
    })
    .then(function () {
      var d = dialog();
      check('unticking unfinished helper explains it becomes your own', /Unchecked unfinished helpers become sessions of your own\./.test(d.textContent), d.textContent);
      check('submit button updates to Delete 3 sessions', !!button('Delete 3 sessions'), d.textContent);
      button('Delete 3 sessions').click();
      return until(function () { return asked().length === 1; }, 3000, 'session_delete called');
    })
    .then(function () {
      var a = asked()[0];
      check('sends ticked helpers in deleteHelpers and unticked unfinished in keepHelpers',
        !!a && a.key === picked[0].key &&
        (a.deleteHelpers || []).join('|') === picked[2].key + '|claude:claude:archived-helper-1' &&
        (a.keepHelpers || []).join('|') === picked[1].key,
        JSON.stringify(a));
    })
    .catch(function (e) { check('ran', false, String(e)); })
    .then(done);
})();
