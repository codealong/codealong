// Checks the main window's chrome (App.css): the title bar, the sidebar and the status bar are one
// ground, the window's, with no line between them; the board and the panel beside it are a card on
// it, rounded at its four corners, with a gutter at the window's right edge and a shadow under it
// on the window's ground, beneath the chrome's rows, whose ring is the card's edge in light and in
// dark (no line of the card's own), the panel's line between it and the board, and none when the
// panel takes the window. Settings, Analytics and the GitHub link are
// icons at the sidebar's foot, named for the keyboard and screen readers, with the theme switch
// after them, and the rail the sidebar folds to has the three. The status bar has no Refresh or
// Accounts button. A chip names a model's own limit only beside its others and says how long
// until each limit resets, with a clock once it's over 70%, a flagged chip's card naming them all.
// A click on the GitHub link opens Codealong's repo, and one on Analytics opens its window. While
// the board is read there's no panel, and the board alone rounds all four corners. At the window's
// least width (980) the grid and its gutter fit, and the status bar's end keeps notices in the
// window beside a meeting and the machine's load.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_GLASS=1 scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_USAGE=scripts/preview/usage-sample.json scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_SIZE=2600,900 PREVIEW_USAGE=scripts/preview/usage-sample.json PREVIEW_TRAINING=scripts/preview/training-sample.json scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_LOADING=1 scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_SIZE=980,700 PREVIEW_HEARTBEAT=1 PREVIEW_NOTICES=scripts/preview/notices-sample.json PREVIEW_INIT=scripts/preview/window-chrome-crowded-init.js scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
// @fixture-run: PREVIEW_SIZE=980,700 PREVIEW_NOTICES=scripts/preview/notices-sample.json PREVIEW_INIT=scripts/preview/window-chrome-crowded-init.js scripts/preview.sh sessions '' scripts/preview/window-chrome-check.js
(function () {
  var REPO = 'https://github.com/codealong/codealong';
  var style = function (el) { return getComputedStyle(el); };
  var clear = function (el) { var b = style(el).backgroundColor; return b === 'rgba(0, 0, 0, 0)' || b === 'transparent'; };
  var rounded = function (el, corners) { return corners.every(function (c) { return parseFloat(style(el)['border' + c + 'Radius']) > 0; }); };
  var shadow = function () { return getComputedStyle(q('.ca-win-body'), '::before'); };
  // The board as the card alone, while the board is being read.
  var alone = async function () {
    var board = await until(function () { return q('.ca-win-body.is-loading > .ca-board'); }, 20000, 'the board, reading');
    check('nothing comes after the board while it reads', board.parentElement.lastElementChild === board, board.parentElement.lastElementChild.className);
    check('the board alone rounds all four corners', rounded(board, ['TopLeft', 'TopRight', 'BottomLeft', 'BottomRight']), ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map(function (c) { return style(board)['border' + c + 'Radius']; }).join(' '));
    check('with no line of its own round it', ['Top', 'Right', 'Bottom', 'Left'].every(function (side) { return style(board)['border' + side + 'Width'] === '0px'; }), ['Top', 'Right', 'Bottom', 'Left'].map(function (side) { return style(board)['border' + side + 'Width']; }).join(' '));
    check('its shadow’s ring is its edge', /0px 0px 0px 1px/.test(shadow().boxShadow), shadow().boxShadow);
    check('its clip-path rounds them', /round/.test(style(board).clipPath), style(board).clipPath);
    var edge = window.innerWidth - board.getBoundingClientRect().right;
    check('with the gutter at the window’s right edge', edge >= 4 && edge <= 12, Math.round(edge) + 'px');
    check('its shadow is the board’s width', Math.abs(parseFloat(shadow().width) - board.getBoundingClientRect().width) <= 1, shadow().width + ' for ' + board.getBoundingClientRect().width);
    done();
  };
  // The window at its least width: everything in it.
  var narrow = function () {
    var body = q('.ca-win-body');
    var kids = Array.prototype.filter.call(body.children, function (c) { return c.getBoundingClientRect().width > 0; });
    var right = Math.max.apply(null, kids.map(function (c) { return c.getBoundingClientRect().right; }));
    check('at its least width the board, the panel and the gutter fit the window', body.scrollWidth <= body.clientWidth && right <= window.innerWidth - 4, 'children reach ' + Math.round(right) + ' of ' + window.innerWidth + ', scroll ' + body.scrollWidth + ' of ' + body.clientWidth);
    var notices = q('.ca-statusbar-end .ca-notice');
    // Crowded (window-chrome-crowded-init.js): the notices and a meeting with a long name.
    var meeting = q('.ca-statusbar-end .ca-meeting.is-line');
    check('the bar is crowded with notices and a meeting', !!notices && !!meeting, 'notice ' + !!notices + ', meeting ' + !!meeting);
    var r = notices && notices.getBoundingClientRect();
    check('and notices stay in the window', !!r && r.right <= window.innerWidth && r.left >= q('.ca-statusbar-end').getBoundingClientRect().left, JSON.stringify(r));
    // What's cut is cut at the left; nothing it shows spills over what's beside it.
    var hits = all('.ca-statusbar-end button').filter(function (b) {
      var r = b.getBoundingClientRect();
      var x = r.left + r.width / 2;
      if (x < q('.ca-statusbar-end').getBoundingClientRect().left) return false;
      var at = document.elementFromPoint(x, r.top + r.height / 2);
      return !(at && b.contains(at));
    });
    check('each button it shows is the one under its middle', hits.length === 0, hits.map(function (b) { return b.textContent.trim() || b.getAttribute('aria-label'); }).join(', '));
  };
  var run = async function () {
    if (q('.ca-win-body.is-loading') || window.__PREVIEW_LOADING__) return alone();
    // The window lays itself out again once the board is read, so it's looked at after that.
    await until(function () { return q('.ca-sessionlist .ca-lane') && q('.ca-sidetoggle'); }, 20000, 'the sessions');
    await wait(300);
    if (!q('.ca-side')) q('.ca-sidetoggle').click();
    await until(function () { return q('.ca-side'); }, 3000, 'the sidebar open');

    var win = q('.ca-win--app');
    var bar = q('.ca-win-bar');
    var side = q('.ca-side');
    var foot = q('.ca-statusbar');
    check('the window has a ground of its own for the chrome', !clear(win) || document.documentElement.classList.contains('is-glass'), style(win).backgroundColor);
    check('the title bar, the sidebar and the status bar draw none over it', clear(bar) && clear(side) && clear(foot), [bar, side, foot].map(function (el) { return style(el).backgroundColor; }).join(' | '));
    check('and no line between them', style(bar).borderBottomWidth === '0px' && style(side).borderRightWidth === '0px' && style(foot).borderTopWidth === '0px', [style(bar).borderBottomWidth, style(side).borderRightWidth, style(foot).borderTopWidth].join(' | '));

    // A session picked (its row, not a group's heading), so its panel is beside the board.
    var lane = q('.ca-sessionlist [id^="row-"][id*="::"]');
    if (!lane) return stopped(new Error('no session row to pick'));
    lane.click();
    var panel = await until(function () { return q('.ca-win-body > .ca-insp.ca-sessinsp'); }, 5000, 'the session’s panel');
    var board = q('.ca-board');
    var b = style(board);
    var p = style(panel);
    check('the board rounds the card’s left corners', parseFloat(b.borderTopLeftRadius) > 0 && parseFloat(b.borderBottomLeftRadius) > 0 && parseFloat(b.borderTopRightRadius) === 0, [b.borderTopLeftRadius, b.borderTopRightRadius, b.borderBottomLeftRadius].join(' '));
    check('and the panel its right ones', parseFloat(p.borderTopRightRadius) > 0 && parseFloat(p.borderBottomRightRadius) > 0 && parseFloat(p.borderTopLeftRadius) === 0, [p.borderTopLeftRadius, p.borderTopRightRadius, p.borderBottomRightRadius].join(' '));
    var edge = window.innerWidth - panel.getBoundingClientRect().right;
    check('with a gutter at the window’s right edge', edge >= 4 && edge <= 12, Math.round(edge) + 'px');
    check('the card meets the title bar and the status bar', Math.abs(board.getBoundingClientRect().top - bar.getBoundingClientRect().bottom) <= 1 && Math.abs(board.getBoundingClientRect().bottom - foot.getBoundingClientRect().top) <= 1, JSON.stringify({ board: board.getBoundingClientRect(), bar: bar.getBoundingClientRect().bottom, foot: foot.getBoundingClientRect().top }));
    // The card's shadow: the board and the panel's width together, under the window's rows.
    var s = shadow();
    var cardWidth = panel.getBoundingClientRect().right - board.getBoundingClientRect().left;
    check('the card casts a shadow', s.content !== 'none' && s.boxShadow !== 'none' && /\d/.test(s.boxShadow), s.content + ' ' + s.boxShadow);
    check('as wide as the board and the panel together', Math.abs(parseFloat(s.width) - cardWidth) <= 1 && Math.abs(parseFloat(s.height) - board.getBoundingClientRect().height) <= 1, s.width + ' × ' + s.height + ' for ' + cardWidth);
    check('it takes no clicks', s.pointerEvents === 'none', s.pointerEvents);
    // Its edge, in each theme as the page is told it (whatever the saved theme): the shadow's ring,
    // with no line of the card's own; the panel's line between it and the board stays.
    var root = document.documentElement;
    var was = root.dataset.theme;
    var edges = ['light', 'dark'].map(function (theme) {
      root.dataset.theme = theme;
      var ring = /0px 0px 0px 1px/.test(shadow().boxShadow);
      var bare = style(board).borderTopWidth === '0px' && style(board).borderLeftWidth === '0px' && style(panel).borderRightWidth === '0px' && style(panel).borderTopWidth === '0px';
      return { theme: theme, ok: ring && bare, said: theme + ': ' + shadow().boxShadow + ' / ' + style(board).borderTopWidth + ' ' + style(panel).borderRightWidth };
    });
    if (was) root.dataset.theme = was; else delete root.dataset.theme;
    check('in light and dark the card’s edge is its shadow’s ring, with no line of its own', edges.every(function (e) { return e.ok; }), edges.map(function (e) { return e.said; }).join(' | '));
    check('the line between the board and the panel stays', p.borderLeftWidth === '1px' && p.borderLeftColor !== 'rgba(0, 0, 0, 0)', p.borderLeftWidth + ' ' + p.borderLeftColor);
    // Expanded to the window, the panel is the card alone: no line at its left, the shadow its box.
    var max = await until(function () { return panel.querySelector('.ca-sessinsp-max'); }, 3000, 'the panel’s Expand');
    max.click();
    await until(function () { return q('.ca-win-body.is-panel-max'); }, 3000, 'the panel taking the window');
    var alonePanel = q('.ca-win-body > .ca-insp');
    check('expanded, the panel has no line at its left', style(alonePanel).borderLeftWidth === '0px', style(alonePanel).borderLeftWidth);
    check('and its shadow is its box', Math.abs(parseFloat(shadow().width) - alonePanel.getBoundingClientRect().width) <= 1, shadow().width + ' for ' + alonePanel.getBoundingClientRect().width);
    q('.ca-win-body .ca-sessinsp-max').click();
    await until(function () { return !q('.ca-win-body.is-panel-max'); }, 3000, 'the list back');
    // The window isn't a stacking context: one would hold its dialogs under what's portalled to the page.
    check('and the window stays no stacking context of its own', style(win).isolation !== 'isolate' && style(win).zIndex === 'auto' && style(win).transform === 'none', style(win).isolation + ' ' + style(win).zIndex);
    // The shadow is first in the body; the sidebar and the status bar, positioned, paint after it.
    check('the sidebar and the status bar paint over the shadow', style(side).position === 'relative' && style(foot).position === 'relative', style(side).position + ' ' + style(foot).position);

    if (window.innerWidth <= 1000) narrow();
    var end = q('.ca-statusbar-end');
    if (window.__PREVIEW_HEARTBEAT__) {
      var pulse = await until(function () { return q('.ca-statusbar-end .ca-pulse'); }, 5000, 'no heartbeat');
      var rect = pulse.getBoundingClientRect();
      check('the whole heartbeat stays in view beside notices', rect.width === 116 && rect.right <= window.innerWidth && rect.left >= end.getBoundingClientRect().left, JSON.stringify(rect));
    }
    check('no refresh button in the status bar', !foot.querySelector('[aria-label="Refresh usage"]'), end.innerHTML.slice(0, 200));
    check('no Accounts, Analytics, Settings or theme there', !end.querySelector('[aria-label="Accounts"], [aria-label="Analytics"], [aria-label="Settings"], .ca-theme'), end.innerHTML.slice(0, 200));

    // A model's own limit is named (its sparkle and name) only beside the chip's other limits.
    var lone = 0, beside = 0;
    var misnamed = all('.ca-statusbar-accts .ca-uchip').filter(function (c) {
      var ms = Array.prototype.slice.call(c.querySelectorAll('.ca-meter'));
      return ms.some(function (m) {
        var label = m.querySelector('.ca-meter-label');
        if (!m.classList.contains('is-model')) return !label;
        if (ms.length === 1) { lone++; return !!label; }
        beside++;
        return !label || !label.querySelector('svg');
      });
    });
    note(lone + ' model limits alone in their chip, ' + beside + ' beside others');
    check('a model’s limit alone in its chip goes unnamed, and is named beside others', misnamed.length === 0, misnamed.map(function (c) { return c.getAttribute('aria-label'); }).join(' | '));
    // Each limit with a reset says how long until it does; the clock marks it only once it's over
    // 70% (StatusBar.tsx RESET_CLOCK_ABOVE).
    var meters = all('.ca-statusbar-accts .ca-uchip .ca-meter');
    var full = meters.filter(function (m) { return parseFloat(m.querySelector('.ca-meter-value').textContent) > 70; });
    // Drawn, not only written: a reset hidden by a rule still has its words.
    var resets = function (m) { var r = m.querySelector('.ca-meter-reset'); return !!r && !!r.textContent.trim() && r.getBoundingClientRect().width > 0; };
    var clocked = function (m) { var r = m.querySelector('.ca-meter-reset'); return !!r && !!r.querySelector('svg'); };
    var early = meters.filter(function (m) { return clocked(m) && parseFloat(m.querySelector('.ca-meter-value').textContent) <= 70; });
    // One with a reset to tell says it, but in a tight chip. The chip's label says each of its
    // limits in order, a reset with each that has one: a chip showing them all lines up with them;
    // one showing one is matched by its percent, and passed over where two share it.
    var due = meters.filter(function (m) {
      var chip = m.closest('.ca-uchip');
      if (chip.classList.contains('is-tight')) return false;
      var said = (chip.getAttribute('aria-label') || '').split('; ');
      var shown = Array.prototype.slice.call(chip.querySelectorAll('.ca-meter'));
      var pct = m.querySelector('.ca-meter-value').textContent + ' used';
      var mine = shown.length === said.length ? [said[shown.indexOf(m)]] : said.filter(function (x) { return x.indexOf(pct) >= 0; });
      return mine.length === 1 && mine[0].indexOf(pct + ', resets') >= 0;
    });
    var missing = due.filter(function (m) { return !resets(m); });
    var unclocked = due.filter(function (m) { return full.indexOf(m) >= 0 && !clocked(m); });
    note(meters.length + ' limits in the chips, ' + full.length + ' over 70%, ' + due.length + ' with a reset to show');
    check('each limit with a reset says how long until it resets', missing.length === 0, missing.map(function (m) { return m.textContent.trim(); }).join(' | '));
    check('the clock marks it only once it’s over 70%', early.length === 0 && unclocked.length === 0, early.concat(unclocked).map(function (m) { return m.textContent.trim(); }).join(' | '));
    // A chip flagged for training has a card in place of its tooltip, so the card names its limits
    // and says when they reset, though the chip shows them all.
    var flagged = q('.ca-statusbar-accts .ca-uchip.is-training');
    if (flagged && flagged.querySelector('.ca-meter')) {
      flagged.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      var trainingCard = await until(function () { return q('.ca-usage-popover.is-training'); }, 3000, 'the flagged chip’s card');
      check('a flagged chip’s card lists its limits', !!trainingCard.querySelector('.ca-ucard-meters .ca-meter'), trainingCard.textContent.slice(0, 120));
      flagged.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
      await until(function () { return !q('.ca-usage-popover'); }, 3000, 'the card gone');
    } else note('no flagged chip with limits to look at');

    var feet = q('.ca-side .ca-side-foot');
    var gear = feet && feet.querySelector('.ca-side-config');
    var chart = feet && feet.querySelector('.ca-side-analytics');
    var github = feet && feet.querySelector('.ca-side-github');
    var theme = feet && feet.querySelector('.ca-theme');
    check('Settings, Analytics, the GitHub link and the theme are at the sidebar’s foot', !!gear && !!chart && !!github && !!theme, feet ? feet.innerHTML.slice(0, 200) : 'no foot');
    if (!gear || !chart || !github || !theme) return done();
    var named = [[gear, 'Settings'], [chart, 'Analytics'], [github, 'Codealong on GitHub']];
    check('icons alone, each named', named.every(function (n) { return n[0].textContent.trim() === '' && n[0].getAttribute('aria-label') === n[1]; }), named.map(function (n) { return n[0].getAttribute('aria-label'); }).join(', '));
    check('in that order, the theme switch after them', gear.getBoundingClientRect().right <= chart.getBoundingClientRect().left && chart.getBoundingClientRect().right <= github.getBoundingClientRect().left && github.getBoundingClientRect().right < theme.getBoundingClientRect().left, '');
    check('at the very foot of the sidebar', Math.abs(feet.getBoundingClientRect().bottom - side.getBoundingClientRect().bottom) <= 1, Math.round(feet.getBoundingClientRect().bottom) + ' of ' + Math.round(side.getBoundingClientRect().bottom));
    github.click();
    await until(function () { return calls('open_url').length === 1; }, 3000, 'the repo opened');
    check('a click on the GitHub link opens the repo', last('open_url').url === REPO, JSON.stringify(sent('open_url')));
    chart.click();
    var usage = await until(function () { return q('.ca-usage'); }, 5000, 'the Analytics window');
    check('a click on Analytics opens its window', !!usage);
    key(document.activeElement || document.body, { key: 'Escape', code: 'Escape' });
    await until(function () { return !q('.ca-usage'); }, 3000, 'the Analytics window shut');

    q('.ca-sidetoggle').click();
    var rail = await until(function () { return q('.ca-rail'); }, 3000, 'the rail');
    var railed = ['Analytics', 'Codealong on GitHub', 'Settings'].map(function (l) { return rail.querySelector('.ca-rail-btn[aria-label^="' + l + '"]'); });
    check('the rail has Analytics, the GitHub link and Settings at its foot, in that order', railed.every(Boolean) && railed[0].nextElementSibling === railed[1] && railed[1].nextElementSibling === railed[2] && rail.lastElementChild === railed[2], railed.map(function (b) { return b ? b.getAttribute('aria-label') : 'missing'; }).join(', '));
    check('nor a line beside it', style(rail).borderRightWidth === '0px' && clear(rail), style(rail).borderRightWidth + ' ' + style(rail).backgroundColor);
    q('.ca-sidetoggle').click();
    await until(function () { return q('.ca-side'); }, 3000, 'the sidebar open again');
    done();
  };
  run().catch(stopped);
})();
