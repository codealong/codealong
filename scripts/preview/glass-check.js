// Checks glass (`[appearance] glass`, src/glass.ts) as the pages draw it. In the main window the
// root says is-glass and draws no ground of its own, the window a see-through tint that the title
// bar, the sidebar and the usage bar draw nothing over (one pane of glass), and the list and its
// panel are one opaque sheet on it, their heads with no ground or line of their own; what sits on
// the glass (the title bar, the usage bar, the sidebar) draws its wells, hovers, selections and
// lines see-through, so they take the glass's tint (styles/glass.css). Controls on live window glass (title bar buttons, the luminous
// frosted search pill, segmented controls, sidebar active items, and usage chips
// on hover) draw as translucent glass pills with no opaque white boxes or palette-tinted borders,
// while a dragged usage chip keeps its opaque ground so chips underneath don't bleed through; and
// nothing draws a blur of its own (WebKit's, stacked on the glass, flickers as the window moves).
// A dashboard has no sheet: its cards lie on the glass, each opaque. In the quick panel the box is a
// solid card, and the ground under it lets only a little of the glass through, as its list is there
// to be read. On Linux there's no glass to let through, so neither page is see-through
// anywhere.
// @fixture-run: PREVIEW_GLASS=1 scripts/preview.sh sessions '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_GLASS=1 scripts/preview.sh quick '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 scripts/preview.sh bar '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 PREVIEW_SCHEME=dark scripts/preview.sh bar '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 PREVIEW_PLATFORM=linux scripts/preview.sh bar '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 scripts/preview.sh notch '' scripts/preview/glass-check.js
// @fixture-run: PREVIEW_GLASS=1 PREVIEW_PLATFORM=linux scripts/preview.sh sessions '' scripts/preview/glass-check.js
(function () {
  var linux = window.__CODEALONG_PLATFORM__ === 'linux';
  // The quick panel's and bar's pages, as their windows say (quick.rs, bar.rs).
  var quick = !!window.__CODEALONG_QUICK__;
  var isBar = !!window.__CODEALONG_BAR__;
  var isNotch = isBar && window.__BAR_MODE__ && window.__BAR_MODE__.mode === 'notch';
  // Before the app's script: every project's sessions, for Send to to list (quick-sendto-check.js).
  if (quick) localStorage.setItem('codealong.quick.project', 'All projects');
  // A color's opacity, as computed (rgb(), rgba()) or as the build writes a token (#rgb, #rrggbb,
  // and #rrggbbaa for one with alpha).
  var alpha = function (color) {
    var c = String(color).trim();
    var hex = c.match(/^#([0-9a-f]{3,8})$/i);
    if (hex) return hex[1].length === 8 ? parseInt(hex[1].slice(6), 16) / 255 : hex[1].length === 4 ? parseInt(hex[1][3] + hex[1][3], 16) / 255 : 1;
    // color-mix() comes out as color(srgb … / alpha).
    var mixed = c.match(/^color\([^)]*\/\s*([\d.]+)\)$/);
    if (mixed) return Number(mixed[1]);
    var m = c.match(/rgba?\(([^)]+)\)/);
    if (m) {
      var p = m[1].split(/[\s,/]+/).filter(Boolean).map(Number);
      return p.length > 3 ? p[3] : 1;
    }
    var cm = c.match(/^color\([^)]*\/\s*([\d.]+)\s*\)$/);
    if (cm) return Number(cm[1]);
    return /^color\(/.test(c) ? 1 : NaN;
  };
  var bg = function (el) { return getComputedStyle(el).backgroundColor; };
  // The background a control's :hover rule gives it, drawn on a probe in `place` (a :hover can't be
  // made to happen here): its color, under whatever it lays over it.
  var rules = function () { return [].concat.apply([], Array.prototype.map.call(document.styleSheets, function (sh) { try { return Array.prototype.slice.call(sh.cssRules); } catch (e) { return []; } })); };
  var hoverOn = function (selector, place) {
    var rule = rules().filter(function (r) { return r.selectorText && r.selectorText.split(',').some(function (s) { return s.trim() === selector; }); })[0];
    if (!rule) return null;
    var probe = document.createElement('div');
    place.appendChild(probe);
    if (rule.style.background) probe.style.background = rule.style.background;
    else probe.style.backgroundColor = rule.style.backgroundColor;
    var color = bg(probe);
    probe.remove();
    return color;
  };
  var hovers = function (selector, place, opaque, what) {
    var color = hoverOn(selector, place);
    check(what, !!color && (opaque ? alpha(color) === 1 : alpha(color) > 0 && alpha(color) < 1), selector + ' → ' + (color || 'no rule for it'));
  };
  var token = function (el, name) { return getComputedStyle(el).getPropertyValue(name).trim(); };
  var run = async function () {
    if (isBar) {
      if (isNotch) {
        await until(function () { return q('.ca-notch'); }, 20000, 'the docked notch');
        check('the docked notch never turns on is-glass', !document.documentElement.classList.contains('is-glass'), document.documentElement.className);
        return;
      }
      var hud = await until(function () { return q('.ca-hud'); }, 20000, 'the floating bar');
      if (linux) {
        check('Linux has no glass on the floating bar', !document.documentElement.classList.contains('is-glass') && alpha(bg(hud)) === 1, document.documentElement.className + ' | ' + bg(hud));
        return;
      }
      await until(function () { return document.documentElement.classList.contains('is-glass'); }, 20000, 'is-glass on the floating bar');
      check('the floating bar lets the glass through', alpha(bg(hud)) < 0.5, bg(hud));
      var barSee = ['--surface-hover', '--surface-selected', '--line', '--line-strong', '--neutral-tint', '--ink-2', '--ink-3'].filter(function (t) { return !(alpha(token(hud, t)) < 1); });
      check('the floating bar draws its hovers, lines, neutral pills and muted ink see-through', barSee.length === 0, barSee.map(function (t) { return t + ' ' + token(hud, t); }).join(', '));
      // The neutral ones (a todo due) are the bar's own glass tint, as light as that is.
      var rings = all('.ca-hud .ca-line-bead');
      if (rings.length) {
        var opaqueRings = rings.filter(function (p) { var a = alpha(bg(p)); return !(a > 0 && a < 1); });
        check('the rings on the floating bar’s line stay translucent over live glass', opaqueRings.length === 0, opaqueRings.map(function (p) { return p.className + ' ' + bg(p); }).join(', '));
      } else note('nothing on the floating bar’s line to inspect');
      var barBlurred = all('body *').filter(function (el) { var cs = getComputedStyle(el); return (cs.backdropFilter || cs.webkitBackdropFilter || 'none') !== 'none'; });
      check('nothing on the floating bar draws a blur of its own over the glass', barBlurred.length === 0, barBlurred.slice(0, 3).map(function (el) { return el.className; }).join(', '));
      return;
    }
    if (quick) {
      var box = await until(function () { return q('.ca-quick-box'); }, 20000, 'the quick panel’s box');
      var card = q('.ca-quick');
      check('the box is a solid card', alpha(bg(box)) === 1, bg(box));
      if (linux) {
        check('the panel keeps its ground', alpha(bg(card)) === 1, bg(card));
        return;
      }
      // It says so once the board comes, after the card is drawn.
      await until(function () { return document.documentElement.classList.contains('is-glass'); }, 20000, 'is-glass on the quick panel’s page');
      check('the ground under the list lets a little of the glass through, and no more, as it’s there to be read', alpha(bg(card)) > 0.6 && alpha(bg(card)) < 0.9, bg(card));
      var over = all('.ca-quick > *').filter(function (c) { return c !== box && !c.classList.contains('ca-scrim') && alpha(bg(c)) > 0; });
      check('nothing else on it draws a ground of its own', over.length === 0, over.map(function (c) { return c.className + ' ' + bg(c); }).join(', '));
      check('the box keeps its solid colours while the list has the glass’s', getComputedStyle(box).getPropertyValue('--line').trim() !== getComputedStyle(q('.ca-quick-list')).getPropertyValue('--line').trim());
      return;
    }
    await until(function () { return q('.ca-statusbar .ca-uchip') && q('.ca-side') && q('.ca-listbar') && q('.ca-bay'); }, 20000, 'the status bar, the sidebar, the strip over the list and a group header');
    var root = document.documentElement;
    var board = q('.ca-board');
    if (linux) {
      check('Linux has no glass: the page doesn’t say is-glass', !root.classList.contains('is-glass'), root.className);
      check('and the board keeps its ground', alpha(bg(board)) === 1, bg(board));
      return;
    }
    check('the page says is-glass', root.classList.contains('is-glass'), root.className);
    check('the page draws no ground of its own, the window only a see-through tint', alpha(bg(document.body)) === 0 && alpha(bg(q('.ca-win'))) < 0.5, bg(document.body) + ' | ' + bg(q('.ca-win')));
    var over = ['.ca-win-bar', '.ca-statusbar', '.ca-side'].filter(function (sel) { return alpha(bg(q(sel))) !== 0; });
    check('the title bar, the status bar and the sidebar are one pane: none draws over the window’s tint', over.length === 0, over.map(function (sel) { return sel + ' ' + bg(q(sel)); }).join(', '));
    check('the list is on a sheet of its own: opaque', alpha(bg(board)) === 1, bg(board));
    ['.ca-win-bar', '.ca-statusbar', '.ca-side'].forEach(function (sel) {
      var el = q(sel);
      var see = ['--surface-sunken', '--surface-hover', '--surface-selected', '--line', '--line-strong', '--neutral-tint', '--ink-2', '--ink-3'].filter(function (t) { return !(alpha(token(el, t)) < 1); });
      check(sel + ' draws its wells, hovers, selections, lines, keycaps and muted ink see-through', see.length === 0, see.map(function (t) { return t + ' ' + token(el, t); }).join(', '));
    });
    var statusBar = q('.ca-statusbar');
    check('secondary and muted ink on the glass keep strong contrast alpha', alpha(token(statusBar, '--ink-2')) >= 0.7 && alpha(token(statusBar, '--ink-3')) >= 0.6, token(statusBar, '--ink-2') + ' | ' + token(statusBar, '--ink-3'));
    check('meter tracks on the glass stay visible', alpha(token(statusBar, '--neutral-tint')) >= 0.1, token(statusBar, '--neutral-tint'));
    check('the status bar has the title bar’s glass', bg(statusBar) === bg(q('.ca-win-bar')), bg(statusBar) + ' | ' + bg(q('.ca-win-bar')));
    // The head of the list and of the panel beside it: the sheet's own, with nothing between them
    // and what they head.
    var headed = [q('.ca-listbar'), q('.ca-sessinsp .ca-panelhead')].filter(Boolean);
    check('the heads draw no ground of their own, nor a line', headed.length === 2 && headed.every(function (h) { return alpha(bg(h)) === 0 && getComputedStyle(h).borderBottomWidth === '0px'; }), headed.map(function (h) { return h.className + ' ' + bg(h) + ' ' + getComputedStyle(h).borderBottomWidth; }).join(', '));
    var panel = q('.ca-sessinsp');
    check('and the panel is the list’s sheet carried on', !!panel && bg(panel) === bg(board), (panel && bg(panel)) + ' | ' + bg(board));
    // A page's own blur, stacked on the glass behind the window, flickers as the window moves.
    var blurred = all('body *').filter(function (el) { var cs = getComputedStyle(el); return (cs.backdropFilter || cs.webkitBackdropFilter || 'none') !== 'none'; });
    check('nothing on the page draws a blur of its own over the glass', blurred.length === 0, blurred.slice(0, 3).map(function (el) { return el.className; }).join(', '));
    // Controls on live window glass draw as thin translucent capsules (no gloss gradient sheen);
    // hovers and sidebar selections are plain translucent tints, while a dragged usage chip stays
    // opaque so sliding chips underneath don't bleed through.
    var winBar = q('.ca-win-bar');
    var platter = q('.ca-win-bar-end > .ca-win-bar-group');
    var search = q('.ca-win-bar .ca-search');
    var seg = q('.ca-win-bar-end > .ca-segctl');
    check('title bar platters are thin translucent glass capsules with no gloss gradient', !!platter && alpha(bg(platter)) > 0 && alpha(bg(platter)) < 1 && getComputedStyle(platter).backgroundImage === 'none' && parseFloat(getComputedStyle(platter).borderTopLeftRadius) >= 100, platter ? bg(platter) + ' img=' + getComputedStyle(platter).backgroundImage + ' r=' + getComputedStyle(platter).borderTopLeftRadius : 'none');
    check('the search pill is frosted glass with plain shortcut text', !!search && alpha(bg(search)) > 0 && alpha(bg(search)) < 1 && getComputedStyle(search).backgroundImage === 'none' && parseFloat(getComputedStyle(search).borderTopLeftRadius) >= 100, search ? bg(search) + ' r=' + getComputedStyle(search).borderTopLeftRadius : 'none');
    var searchKbd = search && search.querySelector('.ca-kbd');
    if (searchKbd) check('search pill shortcut has no pill box inside the pill', alpha(bg(searchKbd)) === 0 && getComputedStyle(searchKbd).borderTopWidth === '0px', bg(searchKbd) + ' b=' + getComputedStyle(searchKbd).borderTopWidth);
    check('the title bar segmented control matches the toolbar platter’s fill and height', !!seg && !!platter && bg(seg) === bg(platter) && parseFloat(getComputedStyle(seg).borderTopLeftRadius) >= 100 && Math.abs(seg.getBoundingClientRect().height - platter.getBoundingClientRect().height) <= 0.5, seg && platter ? bg(seg) + ' h=' + seg.getBoundingClientRect().height + ' vs ' + platter.getBoundingClientRect().height : 'none');
    var navActive = q('.ca-side .ca-nav.is-active');
    if (navActive) check('the active sidebar row is a flat translucent tint', alpha(bg(navActive)) > 0 && alpha(bg(navActive)) < 1 && getComputedStyle(navActive).boxShadow === 'none', bg(navActive) + ' shadow=' + getComputedStyle(navActive).boxShadow);
    hovers('.is-glass .ca-win-bar .ca-search:hover', winBar, false, 'the search pill’s hover is translucent glass');
    var toggle = q('.ca-sidetoggle', winBar);
    check('the sidebar toggle’s hover is a translucent tint, every quiet button’s', toggle.classList.contains('ca-quiet') && alpha(token(toggle, '--control-hover')) > 0 && alpha(token(toggle, '--control-hover')) < 1, token(toggle, '--control-hover'));
    hovers('.is-glass .ca-win-bar-end > .ca-win-bar-group > .ca-btn:hover:not(:disabled)', winBar, false, 'a toolbar platter button’s hover is a translucent tint');
    var round = all('.ca-sidetoggle, .ca-histnav button, .ca-win-bar-end > .ca-win-bar-group > .ca-btn.is-icon', winBar).concat(all('.ca-side-foot .ca-btn--ghost'));
    var ovals = round.filter(function (b) { var r = b.getBoundingClientRect(); return Math.abs(r.width - r.height) > 0.6; });
    check('the title bar’s and the sidebar’s icon buttons are circles', round.length > 4 && ovals.length === 0, ovals.map(function (b) { var r = b.getBoundingClientRect(); return (b.getAttribute('aria-label') || b.title) + ' ' + r.width + 'x' + r.height; }).join(', '));
    hovers('.is-glass .ca-statusbar .ca-uchip:hover:not(.is-lifted)', statusBar, false, 'a usage chip’s hover is a flat translucent tint');
    hovers('.is-glass .ca-statusbar .ca-statusbar-accts.is-sorting .ca-uchip.is-lifted', statusBar, true, 'a dragged usage chip stays opaque over the others');
    // At rest a usage chip is flat, as a status bar's items are: the glass shows through it.
    var chip = q('.ca-statusbar .ca-uchip:not(.is-attn):not(.is-training)');
    if (chip) check('a usage chip at rest draws no ground of its own', alpha(bg(chip)) === 0, bg(chip));
    else note('no usage chip at rest to look at');
    var row = q('.ca-board .ca-lane');
    if (row) check('a row keeps its ground', alpha(bg(row)) === 1, bg(row));
    else note('no row to look at');
  };
  run().then(done).catch(stopped);
})();
