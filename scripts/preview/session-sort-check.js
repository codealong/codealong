// Checks the Sessions list (SessionsView.tsx, App.tsx): Pinned first, and a
// drag still reorders them; the rest under the headings the other views have, by status or the
// newest started first under each. Sort, behind View in the bar over the list (ListBar.tsx
// `ViewMenu`), switches between status and start and remembers it, and View says so while it's off
// its default. The bar stays at the top as the list scrolls, inside the board's edge; its tools are
// each view's own, so PRs has its own Group; the sidebar has no Sort or Rows.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/session-sort-check.js
// It pins three of the shown project's latest sessions itself, in place of yours.
(function () {
  // This runs before the app's script, so the first board the page reads has these pins.
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      // The project the window shows, as boardLists.ts `currentProject` picks it.
      var picked = localStorage.getItem('codealong.project');
      var project = picked === 'All projects' || b.projects.some(function (x) { return x.name === picked; }) ? picked : (b.projects.find(function (x) { return x.name !== 'Elsewhere'; }) || { name: 'All projects' }).name;
      var shown = [];
      b.lanes.forEach(function (l) {
        if (l.hidden || l.device || (project !== 'All projects' && l.project !== project)) return;
        l.sessions.forEach(function (x) { if (!x.visitor && !x.archived) shown.push(x); });
      });
      shown.sort(function (x, y) { return y.lastActivity - x.lastActivity; });
      b.pinned = shown.slice(0, 3).map(function (x) { return x.key; });
      return b;
    });
  };
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-sessionlist .ca-lane')); };
  var ids = function () { return rows().map(function (r) { return r.id; }).join(','); };
  // Sort's choices, behind View over the list (prelude.js `viewChoice`).
  var sortButton = function (label) { return viewChoice(label, 'Sort'); };
  // Each heading's words without its count, in the list's order.
  var headings = function () {
    return Array.prototype.map.call(document.querySelectorAll('.ca-sessionlist .ca-bay'), function (h) { return h.querySelector('span').textContent; });
  };
  var STATUS_HEADS = ['Pinned', 'Needs you', 'Your turn', 'Working', 'Idle', 'Snoozed'];
  // In that order, each once, none left out but those with nothing under them.
  var inOrderOf = function (heads, order) {
    var at = heads.map(function (h) { return order.indexOf(h); });
    return at.every(function (i, n) { return i >= 0 && (n === 0 || i > at[n - 1]); });
  };
  var nav = function (label) {
    return Array.prototype.filter.call(document.querySelectorAll('.ca-side .ca-nav'), function (b) { var l = b.querySelector('.ca-nav-label'); return l && l.textContent === label; })[0];
  };
  var pointer = function (target, type, y) {
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: 400, clientY: y, pointerId: 1, isPrimary: true }));
  };
  say('session sort check: waiting for the board');
  until(function () { return rows().length > 0; }, 20000)
    .then(function () {
      // Sessions' tools, in the strip over the list (ListBar.tsx).
      var bar = document.querySelector('.ca-listbar');
      check('the bar is over the list, outside it', !!bar && !!bar.querySelector('.ca-listtools') && !bar.closest('[role="listbox"]') && bar.getBoundingClientRect().bottom <= rows()[0].getBoundingClientRect().top + 1);
      var sideLabels = Array.prototype.map.call(document.querySelectorAll('.ca-side .ca-side-label'), function (l) { return l.textContent; });
      check('the sidebar has no Sort by or Rows', sideLabels.indexOf('Sort by') < 0 && sideLabels.indexOf('Rows') < 0, sideLabels.join(' | '));
      // The bar sits above the scrolling body, so the list's scrollbar never runs over it.
      var board = document.querySelector('.ca-board');
      var body = document.querySelector('.ca-board > .ca-board-body');
      board.scrollTop = 400;
      check('the board itself does not scroll over its bar', board.scrollTop === 0 && !/(auto|scroll)/.test(getComputedStyle(board).overflowY), 'overflow ' + getComputedStyle(board).overflowY + ', scrolled ' + board.scrollTop);
      check('the list scrolls below the bar, so its scrollbar never goes over it', !!body && body.getBoundingClientRect().top >= bar.getBoundingClientRect().bottom - 0.5 && /(auto|scroll)/.test(getComputedStyle(body).overflowY) && getComputedStyle(body).isolation === 'isolate', body ? 'body at ' + Math.round(body.getBoundingClientRect().top) + ', bar ends ' + Math.round(bar.getBoundingClientRect().bottom) + ', overflow ' + getComputedStyle(body).overflowY + ', isolation ' + getComputedStyle(body).isolation : 'no .ca-board-body');
      if (body) body.scrollTop = 400;
      // At the top of its padding box, inside the card's hairline (App.css).
      var inner = board.getBoundingClientRect().top + board.clientTop;
      var stuck = !body || body.scrollTop === 0 || Math.abs(bar.getBoundingClientRect().top - inner) < 1;
      check('the bar stays at the top as the list scrolls', stuck, 'scrolled ' + (body ? body.scrollTop : 0) + ', bar ' + Math.round(bar.getBoundingClientRect().top) + ', board ' + Math.round(board.getBoundingClientRect().top));
      check('the board clips its card corners cleanly', /^inset\(0(px)?( round [^)]*)?\)$/.test(getComputedStyle(board).clipPath), getComputedStyle(board).clipPath);
      // A row scrolled to from below, as the keyboard's ↑ scrolls to it (App.tsx), shows whole under the bar.
      var second = rows()[1];
      if (body && body.scrollTop > 0 && second) {
        second.scrollIntoView({ block: 'nearest' });
        check('a row scrolled to shows under the bar, not behind it', second.getBoundingClientRect().top >= bar.getBoundingClientRect().bottom - 1, 'row ' + Math.round(second.getBoundingClientRect().top) + ', bar ends ' + Math.round(bar.getBoundingClientRect().bottom));
      }
      if (body) body.scrollTop = 0;
      var view = document.querySelector('.ca-listtools .ca-viewmenu-btn');
      check('the bar names the page and has View, saying nothing while all is as it starts', bar.querySelector('.ca-listtitle > span').textContent === 'Sessions' && !!view && view.getAttribute('aria-label') === 'View' && view.textContent === '' && !!view.title, view ? view.getAttribute('aria-label') + ' ' + view.textContent : 'no View');
      check('headings by status, Pinned first, as the other views head them', headings()[0] === 'Pinned' && inOrderOf(headings(), STATUS_HEADS), headings().join(' | '));
      var counts = Array.prototype.map.call(document.querySelectorAll('.ca-sessionlist .ca-bayblock'), function (b) { return Number(b.querySelector('.ca-bay-count').textContent) === b.querySelectorAll('.ca-lane').length; });
      check('each heading counts the rows under it', counts.length > 1 && counts.every(Boolean));
      var all = rows();
      var pinned = all.filter(function (r) { return r.classList.contains('is-pinned'); });
      check('pinned rows first', pinned.length >= 2 && pinned.every(function (r, i) { return all[i] === r; }), pinned.length + ' pinned');
      var after = all[pinned.length];
      check('the rest are under headings of their own', !after || after.closest('.ca-bayblock') !== pinned[0].closest('.ca-bayblock'));

      // Drag the first pinned row below the last: it becomes the last pin.
      var first = pinned[0];
      var last = pinned[pinned.length - 1].getBoundingClientRect();
      // The calls from here on. The stub finds the page's listeners in __calls, so it's never emptied.
      var from = window.__calls.length;
      pointer(first, 'pointerdown', first.getBoundingClientRect().top + 10);
      pointer(window, 'pointermove', last.top + 20);
      pointer(window, 'pointermove', last.bottom - 2);
      pointer(window, 'pointerup', last.bottom - 2);
      var saved = window.__calls.slice(from).filter(function (c) { return c[0] === 'set_pinned'; })[0];
      var keys = saved ? saved[1].keys : [];
      var moved = first.id.split('::').pop();
      var shownKeys = pinned.map(function (r) { return r.id.split('::').pop(); });
      var order = keys.filter(function (k) { return shownKeys.indexOf(k) >= 0; });
      check('a drag reorders the pins', order[order.length - 1] === moved, JSON.stringify(order));
      // Sort by is clicked once the list shows the new order. A click in the same turn as the
      // drop is taken for the click the drag ends in, and swallowed (useRowDrag.tsx); nobody can
      // click that fast by hand.
      return until(function () {
        var now = rows().filter(function (r) { return r.classList.contains('is-pinned'); });
        return now.length === pinned.length && now[now.length - 1].id === first.id;
      }, 2000, 'the list showing the dragged pin last');
    })
    .then(function () {
      return until(function () { return sortButton('Status'); }, 2000, 'Sort behind View');
    })
    .then(function () {
      var before = ids();
      var settings = Array.prototype.map.call(document.querySelectorAll('.ca-viewmenu-pop .ca-viewmenu-label'), function (l) { return l.textContent; });
      check('View has Sessions’ four settings', settings.join('|') === 'Sort|Group|Started sessions|Rows', settings.join('|'));
      // The settings' choices; what narrows the list, under them, is ViewFilters.tsx's (sidebar-check.js).
      var titled = Array.prototype.every.call(document.querySelectorAll('.ca-viewmenu-pop .ca-viewmenu-seg button'), function (b) { return !!b.textContent.trim() && !!b.title; });
      check('each choice says its words and has a tooltip', titled);
      check('sorted by status to begin with', sortButton('Status') && sortButton('Status').classList.contains('is-on'));
      sortButton('Started').click();
      return until(function () { return localStorage.getItem('codealong.sessionSort') === 'started'; }, 2000).then(function () {
        // Sort orders the rows; the headings are Group's (asked 2026-12-21).
        check('Started keeps the status headings, no day’s', inOrderOf(headings(), STATUS_HEADS), headings().join(' | ') + ' (was ' + before.split(',').length + ' rows)');
        check('and is remembered', localStorage.getItem('codealong.sessionSort') === 'started');
        var said = document.querySelector('.ca-viewmenu-said');
        check('and View says so', !!said && said.textContent === 'by started', said ? said.textContent : 'nothing');
        var nowPinned = rows().filter(function (r) { return r.classList.contains('is-pinned'); });
        check('pinned rows stay first', nowPinned.every(function (r, i) { return rows()[i] === r; }));
        sortButton('Status').click();
        return until(function () { return localStorage.getItem('codealong.sessionSort') === 'status'; }, 2000);
      });
    })
    .then(function () {
      nav('PRs').click();
      return until(function () { return !document.querySelector('.ca-sessionlist'); }, 2000);
    })
    .then(function () {
      return until(function () { return viewChoice('Status', 'Group'); }, 2000, 'PRs’ View');
    })
    .then(function (none) {
      // Its own Group, apart from Sessions': grouped there, PRs starts with none.
      check('PRs has its own View in the bar, its Group its own', none.getAttribute('aria-checked') === 'true');
    })
    .then(done)
    .catch(stopped);
})();
