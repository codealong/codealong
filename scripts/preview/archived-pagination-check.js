// Checks on-demand cursor pagination of archived sessions (archived.rs, useArchivedSessions.ts,
// SessionsView.tsx): when archived sessions stay off Board.lanes and Board.archivedCounts carries
// the totals, opening Sessions makes zero archived_sessions calls while the Archived fold is
// closed, shows the total badge, fetches page 1 (50 rows) on expand with a Show more button for
// the rest, loads the next page via cursor on click, and narrows via archived_sessions on search.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/archived-pagination-check.js
(function () {
  localStorage.removeItem('codealong.showArchived');
  localStorage.removeItem('codealong.sectionFolds');
  localStorage.setItem('codealong.project', 'Northwind');

  var TOTAL = 65;
  var realInvoke = window.__TAURI_INTERNALS__.invoke;
  var seeded = false;

  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = realInvoke(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var lane = (board.lanes || []).filter(function (l) { return l.project === 'Northwind' && !l.hidden && !l.device; })[0];
      if (!lane) return board;
      if (!seeded) {
        seeded = true;
        var meta = Object.assign({}, lane, { sessions: [] });
        var now = Date.now();
        var list = [];
        for (var i = 0; i < TOTAL; i++) {
          list.push({
            lane: meta,
            session: {
              key: 'claude:claude:archived-page-' + i,
              id: 'archived-page-' + i,
              harness: 'claude',
              account: 'claude',
              surface: 'cli',
              status: 'stopped',
              live: false,
              archived: true,
              title: i === 62 ? 'Needle pangolin archive item' : 'Archived sprint task #' + (i + 1),
              headline: 'Stopped',
              detail: null,
              lastActivity: now - (i + 10) * 60e3,
              lastPromptAt: now - (i + 10) * 60e3,
              statusSince: now - (i + 10) * 60e3,
              cwd: lane.path,
              openTarget: 'terminal',
              labels: [],
              artifacts: [],
            },
          });
        }
        window.__ARCHIVED__ = list;
      }
      // Strip any archived sessions from board.lanes and expose counts + rev, as Engine::publish does.
      board.lanes.forEach(function (l) {
        l.sessions = (l.sessions || []).filter(function (s) { return !s.archived; });
      });
      board.archivedCounts = { Northwind: TOTAL };
      board.archivedRev = 1;
      return board;
    });
  };

  var archivedSection = function () { return q('.ca-archived'); };
  var archivedHeader = function () { return q('.ca-archived .ca-bay'); };
  var archivedToggle = function () { return q('.ca-archived .ca-bay button'); };
  var archivedRows = function () { return all('.ca-archived .ca-lane'); };
  var moreBtn = function () { return q('.ca-archived-more'); };
  var searchBox = function () { return q('.ca-listfind input'); };

  say('archived pagination check: waiting for the Sessions view');
  until(function () { return !!archivedToggle() && archivedHeader().textContent.indexOf(String(TOTAL)) >= 0; }, 20000, 'the Archived section header with count')
    .then(function () {
      check('zero archived_sessions calls while the Archived fold is closed', calls('archived_sessions').length === 0, String(calls('archived_sessions').length));
      check('the folded Archived header shows the total count from board.archivedCounts', archivedHeader().textContent.indexOf(String(TOTAL)) >= 0, archivedHeader().textContent);
      check('no archived rows are rendered while folded', archivedRows().length === 0, String(archivedRows().length));
      // Expand the Archived section.
      archivedToggle().click();
      return until(function () { return archivedRows().length === 50 && !!moreBtn(); }, 5000, 'first page of 50 archived rows');
    })
    .then(function () {
      check('expanding Archived fetches page 1 (50 rows)', archivedRows().length === 50 && calls('archived_sessions').length === 1, archivedRows().length + ' rows, ' + calls('archived_sessions').length + ' calls');
      check('Show more button shows the remaining count (15 more)', /Show more \(15 more\)/.test(moreBtn().textContent), moreBtn().textContent);
      // Load page 2 via cursor.
      moreBtn().click();
      return until(function () { return archivedRows().length === TOTAL && !moreBtn(); }, 5000, 'second page of archived rows');
    })
    .then(function () {
      var secondArgs = calls('archived_sessions')[1][1].query;
      check('clicking Show more passes a keyset cursor and loads all 65 rows', !!secondArgs.cursor && archivedRows().length === TOTAL && !moreBtn(), JSON.stringify(secondArgs));
      // Open the list's find bar (⌥⌘F) and search: narrows archived sessions on the server.
      key(document.body, { key: 'ƒ', code: 'KeyF', metaKey: true, altKey: true });
      return until(function () { return !!searchBox(); }, 3000, 'the list’s find bar');
    })
    .then(function () {
      type(searchBox(), 'pangolin');
      return until(function () { return archivedRows().length === 1 && archivedRows()[0].textContent.indexOf('Needle pangolin archive item') >= 0; }, 5000, 'server-filtered archived search result');
    })
    .then(function () {
      check('searching queries archived_sessions and shows the matching archived item from page 2', archivedRows().length === 1 && archivedSection().textContent.indexOf('1') >= 0, archivedRows()[0].textContent);
    })
    .then(done)
    .catch(stopped);
})();
