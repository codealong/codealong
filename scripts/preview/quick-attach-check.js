// Checks the quick panel's + (Quick.tsx, AttachButton.tsx), the one a session's reply box has: first
// in the box's foot, its icon in line with the words above and level with the chips beside it; the
// files picked with it show over the words, as a drop's do, and go with the start. The system's
// dialog, and the panel staying up under it (quick.rs `picking`), can't be shown here. The panel's
// dropdowns, in the foot and over the list, are their words alone, with no down arrow (QuickBar.tsx).
//
// @fixture-run: scripts/preview.sh quick '' scripts/preview/quick-attach-check.js
(function () {
  mockInvoke({ pick_files: ['/tmp/Crash report.log', '/tmp/kestrel-nest.png'] });
  var input = function () { return q('.ca-quick-input textarea'); };
  var bar = function () { return q('.ca-quick-bar'); };
  var plus = function () { return bar() && q('button[aria-label="Attach files"]', bar()); };
  var middle = function (el) { var r = el.getBoundingClientRect(); return (r.top + r.bottom) / 2; };
  var near = function (a, b, by) { return Math.abs(a - b) <= by; };
  // The down arrow's own line (icons.ts `chevron-down`).
  var arrows = function () { return all('.ca-quick-chip path').filter(function (p) { return p.getAttribute('d') === 'M6 9l6 6l6 -6'; }).length; };

  say('quick attach check: waiting for the panel');
  until(function () { return calls('quick_ready').length > 0 && !!input() && !!plus() && all('.ca-quick-chip').length >= 4; }, 30000, 'the quick panel with a + in its foot')
    .then(function () {
      check('it’s first in the box’s foot', bar().firstElementChild === plus(), bar().firstElementChild.className);
      var words = input().getBoundingClientRect().left;
      // The + is drawn 5 of 24 parts in from its icon's edge.
      var icon = q('svg', plus()).getBoundingClientRect();
      var drawn = icon.left + (icon.width * 5) / 24;
      check('in line with the words above', near(drawn, words, 1), Math.round(drawn * 10) / 10 + ' / ' + words);
      check('level with the chips beside it', near(middle(plus()), middle(q('.ca-quick-chip', bar())), 1), middle(plus()) + ' / ' + middle(q('.ca-quick-chip', bar())));
      check('no dropdown has a down arrow, in the foot or over the list', arrows() === 0, arrows() + ' of ' + all('.ca-quick-chip').length);
      check('the foot is on one line', bar().scrollWidth <= bar().clientWidth, bar().scrollWidth + ' / ' + bar().clientWidth);
      type(input(), 'Say why the kestrel build stops');
      plus().click();
      return until(function () { return all('.ca-quick-attached [title]').length > 0; }, 3000, 'the files picked');
    })
    .then(function () {
      var kept = calls('import_attachment').map(function (c) { return c[1].path; });
      check('each file is kept once', kept.join() === '/tmp/Crash report.log,/tmp/kestrel-nest.png', kept.join());
      check('and shows over the words', /Crash report\.log/.test(q('.ca-quick-attached').textContent), q('.ca-quick-attached').textContent);
      check('which stay as written', input().value === 'Say why the kestrel build stops', input().value);
      check('with the panel still up', calls('hide_quick').length === 0);
      q('.ca-quick-start').click();
      return until(function () { return calls('start_from_quick').length > 0; }, 5000, 'the start');
    })
    .then(function () {
      var prompt = calls('start_from_quick')[0][1].spec.prompt;
      check('they go with the start', /kestrel build stops/.test(prompt) && /\[Crash report\.log\]\(files\/\S+\)/.test(prompt) && /images\/|kestrel-nest/.test(prompt), prompt);
    })
    .then(done, stopped);
})();
