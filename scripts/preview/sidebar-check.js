// Checks the sidebar and what narrows a view (Sidebar.tsx, ViewFilters.tsx, ListBar.tsx `ViewMenu`,
// sideLists.ts, App.tsx): the sidebar never scrolls sideways and holds no filters, but says which of
// your machines are online (SideMachines.tsx), each with its card beside it; in the View menu
// statuses and devices toggle, several at once, and Clear unpicks them; the view saves under a name
// there and comes back when picked; what's on shows as chips beside View; ⌃⌘S folds the sidebar to a
// rail of the views and your other machines with no filter button, and ⌃⇧⌘S folds and opens it too;
// and a saved view's menu deletes it.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/sidebar-check.js
(function () {
  var inSide = function (label) {
    return Array.prototype.filter.call(document.querySelectorAll('.ca-side .ca-nav'), function (b) { var l = b.querySelector('.ca-nav-label'); return l && l.textContent === label; })[0];
  };
  var machines = function (where) { return Array.prototype.slice.call(document.querySelectorAll(where + ' .ca-sidemachine')); };
  var menu = function () { return document.querySelector('.ca-viewmenu-pop'); };
  var saved = function (label) {
    return Array.prototype.filter.call(document.querySelectorAll('.ca-viewfilters .ca-nav'), function (b) { var l = b.querySelector('.ca-nav-label'); return l && l.textContent === label; })[0];
  };
  var chip = function (label) {
    return Array.prototype.filter.call(document.querySelectorAll('.ca-viewfilters .ca-side-chip'), function (b) { return b.textContent.indexOf(label) === 0; })[0];
  };
  var stored = function () { return JSON.parse(localStorage.getItem('codealong.savedViews') || '[]'); };
  var devRows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-viewfilters button.ca-viewfilters-devrow')); };
  var clear = function (label) {
    var head = Array.prototype.filter.call(document.querySelectorAll('.ca-viewfilters-head.is-row'), function (h) { return h.firstChild.textContent === label; })[0];
    return head && head.querySelector('.ca-viewfilters-clear');
  };
  var onTheStrip = function (label) {
    return Array.prototype.some.call(document.querySelectorAll('.ca-listfilters .ca-listfilter'), function (c) { return c.textContent.indexOf(label) >= 0; });
  };
  var openMenu = function () {
    if (!menu()) document.querySelector('.ca-viewmenu-btn').click();
    return until(function () { return chip('Your turn'); }, 3000, 'the View menu’s filters');
  };

  say('sidebar check: waiting for the sidebar');
  until(function () { return inSide('Sessions') && document.querySelector('.ca-viewmenu-btn'); }, 20000)
    .then(function () {
      var box = document.querySelector('.ca-side-scroll');
      check('the sidebar never scrolls sideways', box.scrollWidth <= box.clientWidth && getComputedStyle(box).overflowX === 'hidden', box.scrollWidth + ' in ' + box.clientWidth);
      var side = document.querySelector('.ca-side').getBoundingClientRect();
      var body = document.querySelector('.ca-win-body').getBoundingClientRect();
      check('and reaches the bottom of the window', Math.abs(side.bottom - body.bottom) < 1 && Math.abs(side.top - body.top) < 1, side.top + ' to ' + side.bottom + ' in ' + body.top + ' to ' + body.bottom);
      check('it holds no filters: no statuses, devices, ages or saved views', !document.querySelector('.ca-side .ca-side-chip, .ca-side .ca-viewfilters, .ca-side-scroll .ca-segctl'));
      var on = machines('.ca-side').map(function (b) { return b.getAttribute('aria-label') + (b.querySelector('.ca-sidemachine-dot.is-online') ? ' +' : ' -'); }).join(' | ');
      check('it says which of your machines are online', /, this machine, online \+ \| Mac mini, online \+ \| Studio, offline -$/.test(on), on);
      var mini = machines('.ca-side')[1];
      mini.click();
      return until(function () { return document.querySelector('.ca-machinecard'); }, 2000, 'the machine’s card').then(function (c) {
        var r = c.getBoundingClientRect();
        check('a click shows its card beside it, narrowing nothing', r.left >= mini.getBoundingClientRect().right && r.bottom <= innerHeight && /Connected on your tailnet/.test(c.textContent) && !document.querySelector('.ca-listfilters .ca-listfilter'), c.textContent);
        mini.click();
        return until(function () { return !document.querySelector('.ca-machinecard'); }, 2000, 'the card to go');
      });
    })
    .then(openMenu)
    .then(function () {
      check('the View menu has them, under its settings', !!menu().querySelector('.ca-viewmenu-filters.is-under .ca-viewfilters'));
      chip('Your turn').click();
      chip('Needs you').click();
      return wait(50);
    })
    .then(function () {
      check('two statuses pick together, and the menu stays up', !!menu() && chip('Your turn').getAttribute('aria-pressed') === 'true' && chip('Needs you').getAttribute('aria-pressed') === 'true');
      check('each shows as a chip beside View', onTheStrip('Your turn') && onTheStrip('Needs you'));
      clear('Status').click();
      return wait(50);
    })
    .then(function () {
      check('Clear unpicks them', chip('Your turn').getAttribute('aria-pressed') === 'false' && chip('Needs you').getAttribute('aria-pressed') === 'false' && !clear('Status'));
      var rows = devRows();
      if (rows.length < 2) {
        check('devices (run with PREVIEW_DEVICES)', false, rows.length + ' device rows');
        return wait(0);
      }
      rows[0].click();
      rows[1].click();
      return wait(50).then(function () {
        var on = devRows().filter(function (b) { return b.getAttribute('aria-pressed') === 'true'; }).length;
        check('two devices pick together', on === 2, on + ' on');
        clear('Devices').click();
        return wait(50);
      }).then(function () {
        check('and Clear shows every device again', devRows().every(function (b) { return b.getAttribute('aria-pressed') === 'false'; }));
      });
    })
    .then(function () {
      chip('Your turn').click();
      return wait(50);
    })
    .then(function () {
      check('a status chip narrows the view', chip('Your turn').getAttribute('aria-pressed') === 'true');
      document.querySelector('.ca-viewfilters-save').click();
      return wait(50);
    })
    .then(function () {
      var input = document.querySelector('.ca-viewfilters-name');
      check('saving offers a name for the view', !!input && input.value.indexOf('Your turn') >= 0, input && input.value);
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'My turns');
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      return wait(50);
    })
    .then(function () {
      var v = saved('My turns');
      check('the saved view is listed, as the one showing', !!v && v.classList.contains('is-active'));
      check('and stored', stored().length === 1 && stored()[0].filter.join() === 'unread' && stored()[0].view === 'sessions', JSON.stringify(stored()));
      check('Save this view goes while a saved view shows', !document.querySelector('.ca-viewfilters-save'));
      chip('Your turn').click();
      return wait(50);
    })
    .then(function () {
      check('changing a filter leaves the saved view', !saved('My turns').classList.contains('is-active') && !!document.querySelector('.ca-viewfilters-save'));
      saved('My turns').click();
      return wait(50);
    })
    .then(function () {
      check('picking it brings its filter back', chip('Your turn').getAttribute('aria-pressed') === 'true');
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', code: 'KeyS', metaKey: true, ctrlKey: true, bubbles: true }));
      return wait(50);
    })
    .then(function () {
      check('⌃⌘S folds the sidebar to a rail', !!document.querySelector('.ca-rail') && !document.querySelector('.ca-side'));
      check('and it stays folded', localStorage.getItem('codealong.sidebarCollapsed') === '1');
      check('the rail has no filter button', !document.querySelector('.ca-rail-btn[aria-label^="Filter"]'));
      var railed = machines('.ca-rail').map(function (b) { return b.getAttribute('aria-label'); }).join(' | ');
      check('and your other machines, without this one', railed === 'Mac mini, online | Studio, offline', railed);
      check('and the filter on still shows beside View', onTheStrip('Your turn'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', code: 'KeyS', metaKey: true, ctrlKey: true, bubbles: true }));
      return wait(50);
    })
    .then(function () {
      check('⌃⌘S opens it again', !!document.querySelector('.ca-side') && localStorage.getItem('codealong.sidebarCollapsed') === '0');
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'S', code: 'KeyS', metaKey: true, ctrlKey: true, shiftKey: true, bubbles: true }));
      return wait(50);
    })
    .then(function () {
      check('⌃⇧⌘S folds it too', !!document.querySelector('.ca-rail') && !document.querySelector('.ca-side'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'S', code: 'KeyS', metaKey: true, ctrlKey: true, shiftKey: true, bubbles: true }));
      return wait(50);
    })
    .then(function () {
      check('and opens it again', !!document.querySelector('.ca-side'));
      return openMenu();
    })
    .then(function () {
      rightClick(saved('My turns'));
      return wait(100);
    })
    .then(function () {
      var del = window.__menu().filter(function (m) { return m[0] === 'Delete'; })[0];
      check('a saved view’s menu deletes it', !!del, window.__menu().map(function (m) { return m[0]; }).join(' | '));
      if (del) del[1]();
      return wait(50);
    })
    .then(function () {
      check('and it’s gone', !saved('My turns') && stored().length === 0, JSON.stringify(stored()));
    })
    .catch(function (e) { check('ran', false, String(e)); })
    .then(done);
})();
