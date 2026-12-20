// Checks the filters on as chips over the list (ListBar.tsx `FilterChips`) on a narrow window, picked
// in the View menu (ViewFilters.tsx) and the menu put away, the sidebar folded: a chip for the age
// and for each status and agent picked, each with its × and, with several, Clear, all of them in sight on the strip however many there are (a name gives way,
// then they wrap), with the scrolling list starting right under the strip however tall they make
// it; a × takes its own filter off, and Clear takes them all off.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=860,640 scripts/preview.sh sessions '' scripts/preview/list-filters-check.js
(function () {
  localStorage.setItem('codealong.age', '7d');
  var chips = function () { return all('.ca-listfilters .ca-listfilter'); };
  var label = function (words) { return all('.ca-viewfilters-head').filter(function (l) { return l.textContent.trim().indexOf(words) === 0; })[0]; };
  var picks = function (words, n) {
    var l = label(words);
    var row = l && l.nextElementSibling;
    return row ? all('.ca-side-chip', row).slice(0, n) : [];
  };
  // A filter's name in the View menu, without the count after it.
  var named = function (c) {
    var count = q('.ca-side-chip-count', c);
    return c.textContent.slice(0, count ? c.textContent.length - count.textContent.length : undefined).trim();
  };
  var picked = [];
  // The strip's height on one line, before any chip.
  var oneLine = 0;
  // Whole on the screen, inside the board and the strip.
  var inSight = function (el) {
    var r = el.getBoundingClientRect();
    var board = q('.ca-board').getBoundingClientRect();
    var strip = q('.ca-listbar').getBoundingClientRect();
    return r.width > 0 && r.left >= board.left - 0.5 && r.right <= board.right + 0.5 && r.top >= strip.top - 0.5 && r.bottom <= strip.bottom + 0.5;
  };

  say('list filters check: waiting for the View menu');
  until(function () { return q('.ca-listbar') && viewFilters() && label('Status'); }, 20000, 'the View menu’s filters and the strip')
    .then(function () {
      oneLine = q('.ca-listbar').offsetHeight;
      picks('Status', 2).concat(picks('Agents', 3)).forEach(function (c) {
        picked.push(named(c));
        c.click();
      });
      return wait(200);
    })
    .then(function () {
      // Put the menu away: the chips beside its button say what's on.
      q('.ca-viewmenu-btn').click();
      return until(function () { return !q('.ca-viewmenu-pop'); }, 3000, 'the View menu put away');
    })
    .then(function () {
      var toggle = q('.ca-sidetoggle.is-on');
      if (toggle) toggle.click();
      return until(function () { return !q('.ca-sidetoggle.is-on') && chips().length > 2; }, 3000, 'the chips, the sidebar folded');
    })
    .then(function () {
      // However short the names this Mac's agents have, the chips wrap in a strip this narrow.
      q('.ca-listbar').style.maxWidth = '320px';
      return wait(500);
    })
    .then(function () {
      var n = chips().length;
      var said = chips().map(function (c) { return c.textContent; });
      check('a chip for the age and for each pick, as the View menu names it', picked.length >= 3 && n === picked.length + 1 && /^Last 7 days/.test(said[0]) && picked.every(function (p) { return said.indexOf(p) > 0; }), 'picked ' + picked.join(', ') + '; chips ' + said.join(' | '));
      var xs = chips().map(function (c) { return q('button', c); });
      check('each chip’s × is in sight', xs.every(function (x) { return x && inSight(x); }), xs.filter(function (x) { return !x || !inSight(x); }).length + ' out of sight');
      var clear = q('.ca-listfilters-clear');
      check('Clear is in sight', !!clear && inSight(clear));
      var strip = q('.ca-listbar');
      var body = q('.ca-board > .ca-board-body');
      check('the chips wrap, the strip taller than its one line', strip.offsetHeight > oneLine + 10, strip.offsetHeight + ' from ' + oneLine);
      check('the scrolling list starts right under the taller strip', !!body && Math.abs(body.getBoundingClientRect().top - strip.getBoundingClientRect().bottom) < 1, 'body ' + (body && Math.round(body.getBoundingClientRect().top)) + ', strip ends ' + Math.round(strip.getBoundingClientRect().bottom));
      check('each × says what it takes off', xs.every(function (x) { return /^Stop filtering to ./.test(x.getAttribute('aria-label') || ''); }), xs.map(function (x) { return x.getAttribute('aria-label'); }).join(' | '));
      var last = chips()[n - 1].textContent;
      q('button', chips()[n - 1]).click();
      return until(function () { return chips().length === n - 1; }, 3000, 'one chip fewer').then(function () {
        check('a × takes its own filter off', chips().every(function (c) { return c.textContent !== last; }), last);
      });
    })
    .then(function () {
      q('.ca-listfilters-clear').click();
      return until(function () { return chips().length === 0; }, 3000, 'no chips');
    })
    .then(function () {
      check('Clear takes them all off, the age too', localStorage.getItem('codealong.age') === 'all' && !q('.ca-rail-btn[aria-label^="Filtered"]'), localStorage.getItem('codealong.age'));
    })
    .then(done)
    .catch(stopped);
})();
