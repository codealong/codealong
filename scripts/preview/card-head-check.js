// Checks the head of a card in the waiting window (PanelHead.tsx, the main window's panels' too:
// heads-check.js) from wide to narrow: its name, its mark and its buttons keep to one line and
// inside it, the name always with room, ⋯ and Next always there, and as it narrows the icons' keys
// go to their tooltips, never under them, and then icons go, what they do being in ⋯ with their
// keys. Its buttons are as far from each other, by what's drawn, Back and Next too (asked
// 2026-12-24). ⋯ drops the card's own menu. What's under the head comes close under it. The third
// run has a PR's card (PrCard.tsx), whose head is the PR panel's.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/card-head-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_PLATFORM=linux scripts/preview.sh waiting '' scripts/preview/card-head-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/waiting-review-init.js scripts/preview.sh waiting '' scripts/preview/card-head-check.js
(function () {
  var head = function () { return q('.ca-waiting .ca-panelhead'); };
  var shows = function (el) { return el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden'; };
  var icons = function (h) { return all('.ca-panelhead-acts > *', h).filter(shows); };
  var middle = function (el) { var r = el.getBoundingClientRect(); return r.top + r.height / 2; };

  // How the head stands at its width: what's wrong with it, or null.
  var standing = function (h) {
    var box = h.getBoundingClientRect();
    var name = q('.ca-panelhead-name > h3', h).getBoundingClientRect();
    var buttons = all('.ca-hotkeys .ca-hotkey', h).filter(shows);
    var level = middle(q('.ca-panelhead-name > h3', h));
    if (buttons.some(function (b) { return Math.abs(middle(b) - level) > 1.5; })) return 'the buttons aren’t level with the name';
    if (buttons.some(function (b) { return b.getBoundingClientRect().right > box.right + 0.5; })) return 'the buttons ran past the head';
    var stacked = all('kbd', h).filter(shows).filter(function (k) { return Math.abs(middle(k) - level) > 2.5; })[0];
    if (stacked) return stacked.textContent + ' is off the line';
    var unsaid = all('kbd', h).filter(function (k) { return !shows(k) && !k.parentNode.disabled && k.parentNode.title.indexOf(k.textContent) < 0; })[0];
    if (unsaid) return unsaid.textContent + ' is said nowhere';
    var over = overlap(buttons);
    if (over) return over;
    if (name.right > q('.ca-hotkeys', h).getBoundingClientRect().left + 0.5) return 'the name runs under the buttons';
    if (name.width < 60) return 'the name has ' + Math.round(name.width) + 'px';
    if (!shows(q('.is-more', h)) || !shows(q('.is-next', h))) return 'no ⋯ or no Next';
    return null;
  };

  say('card head check: waiting for a card');
  until(function () { return head() && q('.is-more', head()); }, 20000, 'no head over a session or a PR')
    .then(async function () {
      var root = q('.ca-waiting');
      var widths = [1100, 960, 820, 760, 700, 640, 580, 520];
      var wrong = null;
      var most = 0;
      var least = 99;
      for (var i = 0; i < widths.length && !wrong; i++) {
        root.style.width = widths[i] + 'px';
        wrong = standing(head());
        most = Math.max(most, icons(head()).length);
        least = Math.min(least, icons(head()).length);
        if (wrong) check('at ' + widths[i] + 'px the head is one line, its name with room', false, wrong);
      }
      if (!wrong) check('from ' + widths[0] + ' to ' + widths[widths.length - 1] + 'px the head is one line, its name with room, icons going as it narrows', least < most, least + ' to ' + most + ' icons');
      [1100, 700].forEach(function (w) {
        root.style.width = w + 'px';
        var bad = uneven(head());
        check('at ' + w + 'px its buttons are as far from each other, by what’s drawn, and level', !bad, bad);
      });
      root.style.width = '';

      var name = q('.ca-panelhead-name > h3', head()).getBoundingClientRect();
      var next = head().nextElementSibling;
      var first = Math.min.apply(null, all('*', next).filter(function (el) { return [].some.call(el.childNodes, function (n) { return n.nodeType === 3 && n.nodeValue.trim(); }) && el.getBoundingClientRect().width > 1; }).map(function (el) { return el.getBoundingClientRect().top; }));
      check('what’s under it comes close under its name', first - name.bottom >= 1 && first - name.bottom <= 14, (first - name.bottom) + 'px');

      var before = menus();
      q('.is-more', head()).click();
      await until(function () { return menus() > before; }, 3000, 'no menu from ⋯');
      var labels = menuLabels();
      check('⋯ drops its own menu, Snooze among it', labels.some(function (l) { return /^Snooze/.test(l); }) && labels.length > 6, labels.join(' | '));
    })
    .then(done, stopped);
})();
