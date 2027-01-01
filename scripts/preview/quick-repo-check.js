// Checks where the quick panel starts a session: a repo, and the worktree in it, from one menu
// (RepoMenu.tsx; quick.ts `repoChoices`, `repoWorktrees`, `startLaneIn`). ⌘T lists each repo once,
// a line each, with General chat and Another folder… in sight under them; what's typed finds the
// worktrees it names too, a pick of one starting there. A repo picked starts where new work goes in
// it: a reusable worktree ready for it, else its main checkout. ⌘B opens the same menu with that
// repo's worktrees under it, its main checkout first, then New worktree, the ones ready for new work
// and the pinned ones, and the rest behind one row that says how many, as → and the arrow on a
// repo's line do; New worktree, where the account makes one, says so on the chip and on Start's
// tooltip, and a start with it goes from the main checkout. On main the chip says the repo alone,
// while that repo's line in the menu always says the worktree, which picking the line keeps.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-repo-check.js
// The board needs a repo with its main checkout and a worktree that isn't reusable.
(function () {
  localStorage.setItem('codealong.quick.project', 'All projects');
  var input = function () { return q('.ca-quick-input textarea'); };
  var repoChip = quickBox.at;
  var chipSays = function () { return q('span', repoChip()).textContent; };
  var filter = function () { return q('.ca-picker-filter'); };
  var options = function () { return all('.ca-picker-opt'); };
  var title = function (o) { return o.querySelector('.ca-picker-title').textContent; };
  var listed = function () { return all('.ca-picker-list .ca-picker-opt'); };
  var titles = function () { return listed().map(title); };
  var inside = function () { return all('.ca-picker-list .ca-picker-opt.is-under'); };
  var named = function (title) { return options().filter(function (o) { return o.querySelector('.ca-picker-title').textContent === title; })[0]; };
  var more = function () { return inside().filter(function (o) { return !!o.querySelector('.ca-picker-more'); })[0]; };
  var startTitle = function () { return quickBox.does().split(' · ')[0]; };
  var press = function (letter) { key(input(), { key: letter, code: 'Key' + letter.toUpperCase(), metaKey: true }); };
  var closed = function () { return until(function () { return !filter(); }, 3000, 'the menu closed'); };
  var opened = function () { return until(function () { return options().length > 0; }, 3000, 'a menu'); };
  var lanes = [];
  var repo = null;
  var pinned = [];

  say('quick repo check: waiting for the panel');
  until(function () { return !!input() && !!repoChip() && !repoChip().disabled && calls('quick_ready').length > 0; }, 20000, 'the repo chip')
    .then(function () { return window.__TAURI_INTERNALS__.invoke('get_board'); })
    .then(function (board) {
      pinned = board.pinnedWorktrees || [];
      lanes = board.lanes.filter(function (l) { return !l.startsChats && !l.hidden && !l.device; });
      var of = function (r) { return lanes.filter(function (l) { return l.project === r.project && l.repo === r.repo; }); };
      // A repo with its main checkout and a worktree that's neither reusable nor pinned.
      repo = lanes.filter(function (l) { return l.origin === 'main' && of(l).some(function (w) { return w.origin !== 'main' && !w.reuse && pinned.indexOf(w.id) < 0; }); })[0];
      if (!repo) throw new Error('no repo on the board with its main checkout and a worktree kept for one piece of work');
      repo = { project: repo.project, repo: repo.repo, lanes: of(repo) };
      press('t');
      return opened();
    })
    .then(function () {
      check('General chat and Another folder… are in sight under the list', all('.ca-picker-apart .ca-picker-opt').map(title).join(' | ') === 'General chat | Another folder…', all('.ca-picker-apart .ca-picker-opt').map(title).join(' | '));
      var repos = listed().filter(function (o) { return !o.classList.contains('is-under') && !o.querySelector('.ca-picker-more'); });
      var keys = repos.map(function (o) { return title(o) + ' of ' + ((o.querySelector('.ca-picker-detail') || {}).textContent || ''); });
      check('each repo is listed once', repos.length > 0 && keys.every(function (k, i) { return keys.indexOf(k) === i; }), keys.join(' | '));
      check('on a line of its own', repos.every(function (o) { return o.getBoundingClientRect().height <= 32; }), repos.map(function (o) { return o.getBoundingClientRect().height; }).join(' '));
      // A worktree's name that names no repo.
      var buried = repo.lanes.filter(function (l) { return l.origin !== 'main' && !l.reuse && pinned.indexOf(l.id) < 0; });
      var hidden = buried.filter(function (l) { return !lanes.some(function (r) { return (r.repo + ' ' + r.project).toLowerCase().indexOf(l.callsign.toLowerCase()) >= 0; }); })[0];
      if (!hidden) {
        note('every worktree kept for one piece of work in ' + repo.repo + ' is named like a repo: finding one by name not checked');
        return null;
      }
      type(filter(), hidden.callsign);
      return wait(100).then(function () {
        check('a worktree’s name finds it, after its repo', title(options()[0]) === hidden.repo + ' / ' + hidden.callsign, titles().join(' | '));
        key(filter(), { key: 'Enter' });
        return closed();
      }).then(function () {
        check('and ⏎ starts there', chipSays() === hidden.repo + ' / ' + hidden.callsign, chipSays());
        return null;
      });
    })
    .then(function () {
      if (filter()) press('t');
      return closed().then(function () { press('t'); return opened(); });
    })
    .then(function () {
      // The repo it starts in says the worktree on its line, second to its name, and no other does.
      var at = quickBox.repo() + ' / ' + quickBox.tree();
      var row = quickBox.line(quickBox.repo());
      var said = listed().filter(function (o) { return !o.classList.contains('is-under') && title(o).indexOf(' / ') >= 0; }).map(title);
      check('the repo it starts in says the worktree on its line, and no other repo does', said.join(' | ') === at && title(row) === at, said.join(' | ') + ', at ' + at);
      var parts = all('.ca-quick-at > span', row).map(function (s) { return getComputedStyle(s).color; });
      check('second to the repo’s name', parts.length === 2 && parts[0] !== parts[1], parts.join(' | '));
      row.click();
      return closed().then(function () {
        check('picked, its line changes nothing', quickBox.repo() + ' / ' + quickBox.tree() === at, chipSays());
        press('t');
        return opened();
      });
    })
    .then(function () {
      // From another repo, so it's the repo that's picked.
      var other = listed().filter(function (o) { return !o.classList.contains('is-under') && !o.querySelector('.ca-picker-more') && title(o).split(' / ')[0] !== repo.repo; })[0];
      if (!other) throw new Error('no other repo on the board than ' + repo.repo);
      other.click();
      return closed().then(function () { press('t'); return opened(); });
    })
    .then(function () {
      type(filter(), repo.repo);
      return wait(100);
    })
    .then(function () {
      var row = quickBox.line(repo.repo);
      check('the repo is a row of its own', !!row, titles().join(' | '));
      row.click();
      return closed();
    })
    .then(function () {
      var ready = repo.lanes.filter(function (l) { return l.origin !== 'main' && (l.reuse === 'free' || l.reuse === 'landed'); }).map(function (l) { return l.callsign; });
      var at = quickBox.tree();
      check('a repo picked starts where new work goes in it', quickBox.repo() === repo.repo && (at === 'main' || ready.indexOf(at) >= 0), chipSays() + ' (ready: ' + ready.join(', ') + ')');
      press('b');
      return opened();
    })
    .then(function () {
      var trees = inside().map(title);
      check('⌘B lists the repo’s worktrees under it, main first, then New worktree', trees[0] === 'main' && trees[1] === 'New worktree' && inside()[0].previousElementSibling === quickBox.line(repo.repo), titles().join(' | '));
      check('each under the repo’s name', Math.abs(q('.ca-picker-title', inside()[0]).getBoundingClientRect().left - q('.ca-picker-title', quickBox.line(repo.repo)).getBoundingClientRect().left) < 1);
      check('on the one picked', title(q('.ca-picker-opt.is-on')) === quickBox.tree(), title(q('.ca-picker-opt.is-on')));
      var front = repo.lanes.filter(function (l) { return l.origin === 'main' || l.reuse === 'free' || l.reuse === 'landed' || pinned.indexOf(l.id) >= 0; }).length;
      var rest = repo.lanes.length - front;
      var row = more();
      check('the rest behind one row that says how many', rest < 2 ? !row : !!row && title(row) === rest + ' more' && trees.length === front + 2, trees.join(' | ') + ', ' + front + ' in front of ' + rest);
      if (row) row.click();
      return until(function () { return !more(); }, 3000, 'the rest of its worktrees').then(function () {
        check('which lists them all', !more() && inside().length === repo.lanes.length + 1, inside().length + ' of ' + repo.lanes.length);
        // ← goes out to the repo, then folds its worktrees, and its arrow opens them again.
        key(filter(), { key: 'ArrowLeft' });
        return until(function () { return q('.ca-picker-opt.is-on') === quickBox.line(repo.repo); }, 3000, '← going out to the repo');
      }).then(function () {
        key(filter(), { key: 'ArrowLeft' });
        return until(function () { return inside().length === 0; }, 3000, '← folding its worktrees');
      }).then(function () {
        check('← goes out to the repo and folds them', q('.ca-picker-opt.is-on') === quickBox.line(repo.repo), titles().join(' | '));
        q('.ca-picker-open', quickBox.line(repo.repo)).click();
        return until(function () { return inside().length > 0; }, 3000, 'the arrow opening them');
      }).then(function () {
        check('the arrow on its line opens them, and picks nothing', inside().length > 1 && !!filter(), titles().join(' | '));
        var tree = named('New worktree');
        if (tree.disabled) {
          note('the account picked makes no worktree here (' + tree.title + '): New worktree not picked');
          return named('main');
        }
        tree.click();
        return closed().then(function () {
          check('New worktree says so on the chip', chipSays() === repo.repo + ' / new worktree', chipSays());
          check('and Start says so', startTitle() === 'Start in a new worktree of ' + repo.repo, startTitle());
          type(input(), 'Tidy the release notes');
          key(input(), { key: 'Enter', metaKey: true });
          return until(function () { return sent('start_from_quick').length > 0; }, 5000, 'the start');
        }).then(function () {
          var spec = sent('start_from_quick').pop().spec;
          var main = repo.lanes.filter(function (l) { return l.origin === 'main'; })[0];
          check('which its harness makes from the main checkout, whichever worktree was picked', spec.worktree === true && spec.laneId === main.id, JSON.stringify({ laneId: spec.laneId, worktree: spec.worktree }));
          press('b');
          return opened().then(function () { return named('main'); });
        });
      });
    })
    .then(function (main) {
      main.click();
      return closed();
    })
    .then(function () {
      var callsign = repo.lanes.filter(function (l) { return l.origin === 'main'; })[0].callsign;
      check('on main the chip says the repo alone', chipSays() === repo.repo, chipSays());
      check('and Start names the checkout', startTitle() === 'Start in ' + callsign + ' (main)', startTitle());
      done();
    })
    .catch(stopped);
})();
