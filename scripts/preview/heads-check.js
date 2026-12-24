// Checks a page's title and its panel's read across: in every view one size and weight, on one
// line at one height, however wide the panel is and whatever is said under the title
// (ListBar.css, PanelHead.css), that Next is as quiet as the actions beside it, with nothing
// drawn behind it, that the head's buttons keep to its one line from wide to narrow, no key under
// its icon, a key that isn't shown being in its tooltip, that its icons are as far from each other,
// by what's drawn, with Snooze's ⌄ close to its moon, and that what's under a title comes close
// under it, a session's helpers above all, and a list's first group under the page's, with little
// room over either (asked 2026-12-23).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/heads-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=980,700 scripts/preview.sh sessions '' scripts/preview/heads-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  // Where an element's first line of text sits, by an empty box on its baseline, and its type.
  var line = function (el) {
    var mark = document.createElement('span');
    mark.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline';
    el.insertBefore(mark, el.firstChild);
    var y = mark.getBoundingClientRect().bottom;
    mark.remove();
    var type = getComputedStyle(el);
    return { y: y, type: type.fontSize + ' ' + type.fontWeight + ' ' + type.lineHeight };
  };
  var LIST = '.ca-listtitle > span';
  var PANEL = '.ca-panelhead-name > :is(h2, h3)';
  var pick = function (row) { row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  // The room over the title and from its line to the first words or glyph (a button, to its edge) at
  // the panel's left under it, and between the head's keys and the ways to open it, which are at the right.
  var spacing = function () {
    var head = q('.ca-panelhead'), body = head.nextElementSibling;
    var title = q(PANEL).getBoundingClientRect(), left = head.getBoundingClientRect().left;
    var tops = all('*', body).filter(function (el) {
      var says = el.tagName.toLowerCase() === 'svg' || [].some.call(el.childNodes, function (n) { return n.nodeType === 3 && n.nodeValue.trim(); });
      var r = el.getBoundingClientRect();
      return says && r.width > 1 && r.height > 1 && r.left < left + 80;
    }).map(function (el) { return (el.closest('.ca-btn') || el).getBoundingClientRect().top; });
    var tools = q('.ca-sessinsp-tools, .ca-prinsp-tools', body);
    var keys = all('kbd', head).filter(function (k) { return k.getClientRects().length; }).map(function (k) { return k.getBoundingClientRect().bottom; });
    return {
      over: title.top - head.getBoundingClientRect().top,
      under: Math.min.apply(null, tops) - title.bottom,
      tools: tools && keys.length ? tools.getBoundingClientRect().top - Math.max.apply(null, keys) : null,
    };
  };
  // From the page's title to the words of its list's first heading, whichever kind it is; null where
  // the list starts with none.
  var firstGroup = function () {
    var words = q('.ca-board-list [role="heading"] :is(.ca-bay-count, .ca-grouphead-count)');
    return words && words.getBoundingClientRect().top - q(LIST).getBoundingClientRect().bottom;
  };
  // Groups the view's list from its View menu; false where it has no such choice.
  var grouped = async function (how) {
    q('.ca-listbar .ca-viewmenu-btn').click();
    var pop = await until(function () { return q('.ca-viewmenu-pop'); }, 3000, 'the View menu');
    var choice = all('.ca-viewmenu-seg[aria-label="Group"] button', pop).filter(function (b) { return b.textContent === how; })[0];
    if (choice) choice.click();
    q('.ca-listbar .ca-viewmenu-btn').click();
    await until(function () { return !q('.ca-viewmenu-pop'); }, 3000, 'the View menu gone');
    return !!choice;
  };
  var close = function (what) {
    var s = spacing();
    check(what + ' comes close under its title, with little room over it', s.under >= 1 && s.under <= 12 && s.over <= 14.5, JSON.stringify(s));
    check('and its buttons clear of the head’s keys', s.tools === null || s.tools >= 4, JSON.stringify(s));
  };
  // What of the head's buttons isn't on its title's line at the width it has, or null.
  var offLine = function () {
    var middle = function (el) { var r = el.getBoundingClientRect(); return r.top + r.height / 2; };
    var level = middle(q(PANEL));
    var wrong = null;
    all('.ca-panelhead .ca-hotkeys .ca-hotkey').filter(function (b) { return b.getClientRects().length; }).forEach(function (b) {
      var name = b.getAttribute('aria-label') || b.textContent;
      all('.ca-icon, span:not(.ca-sr), kbd', b).filter(function (el) { return el.getClientRects().length; }).forEach(function (el) {
        if (Math.abs(middle(el) - level) > 2.5) wrong = wrong || name + ' has its ' + el.tagName.toLowerCase() + ' ' + (middle(el) - level).toFixed(1) + 'px off the line';
      });
      var key = q('kbd', b);
      if (key && !key.getClientRects().length && b.title.indexOf(key.textContent) < 0) wrong = wrong || name + ' says its key nowhere';
    });
    return wrong;
  };
  // What's wrong with the thread of a tree of two sessions and what's finished under them, drawn as
  // the head's tree is, or null. A border is cut to whole pixels and a distance isn't, so the
  // thread placed by the turn's width was a pixel beside it at 110% (asked 2026-12-23).
  var threads = function (tree) {
    var kin = '<div class="ca-sessinsp-kid goes-on"><button class="ca-sessinsp-kin"><span class="ca-sessinsp-elbow"></span>Atlas</button></div>';
    var t = tree.cloneNode(false);
    t.innerHTML = '<div class="ca-sessinsp-kids">' + kin + kin + '</div><button class="ca-sessinsp-kids-more has-above"><span class="ca-sessinsp-elbow"></span>Show 1 finished</button>';
    tree.after(t);
    var pieces = all('.ca-sessinsp-elbow', t).map(function (e) {
      var turn = getComputedStyle(e, '::before'), on = getComputedStyle(e, '::after'), top = e.getBoundingClientRect().top + parseFloat(on.top);
      return { edges: [turn.left, on.left], top: top, bottom: top + parseFloat(on.height) };
    });
    t.remove();
    var apart = pieces.filter(function (p) { return p.edges[0] !== p.edges[1]; })[0];
    if (apart) return 'the turn is at ' + apart.edges[0] + ', the thread at ' + apart.edges[1];
    var short = pieces.slice(1).filter(function (p, i) { return pieces[i].bottom - p.top < 0.9; })[0];
    return short ? 'a piece starts ' + (short.top - pieces[pieces.indexOf(short) - 1].bottom) + 'px from the end of the one over it' : null;
  };
  // From each of the head's icons to the next, by what's drawn of them and not their buttons' boxes;
  // `own` is from Snooze's to its ⌄.
  var gaps = function () {
    var drawn = all('.ca-panelhead :is(.ca-panelhead-acts, .is-more) .ca-icon').filter(function (i) { return i.getClientRects().length; }).map(function (i) {
      var shapes = all('*', i).map(function (s) { return s.getBoundingClientRect(); });
      return { left: Math.min.apply(null, shapes.map(function (r) { return r.left; })), right: Math.max.apply(null, shapes.map(function (r) { return r.right; })), more: !!i.closest('.is-split-more') };
    });
    var said = { between: [], own: null };
    drawn.slice(1).forEach(function (d, i) {
      var gap = d.left - drawn[i].right;
      if (d.more) said.own = gap;
      else said.between.push(gap);
    });
    return said;
  };
  try {
    await until(function () { return q('.ca-lane[id^="row-"]'); }, 20000, 'no session rows');
    var first = null;
    var views = ['Sessions', 'PRs', 'Todo', 'Schedules'];
    for (var i = 0; i < views.length; i++) {
      var view = views[i];
      var nav = all('.ca-side .ca-nav').filter(function (n) { return n.querySelector('.ca-nav-label') && n.querySelector('.ca-nav-label').textContent === view; })[0];
      if (!nav) throw new Error('no ' + view + ' in the sidebar');
      nav.click();
      await until(function () { return q(LIST) && q(LIST).textContent === view; }, 5000, view + '’s title');
      var row = q('.ca-board .ca-lane[id^="row-"]');
      if (row) {
        pick(row);
        await until(function () { return q(PANEL); }, 5000, view + '’s panel');
      }
      var list = line(q(LIST));
      first = first || list;
      check(view + ' is named at one size, at one height, as every page is', list.type === first.type && Math.abs(list.y - first.y) < 0.6, JSON.stringify([first, list]));
      var apart = firstGroup();
      if (apart !== null) check(view + '’s first group comes close under it', apart >= 6 && apart <= 18, apart + 'px');
      // Grouped by repo, its first heading is another kind (LaneRow.css `.ca-grouphead`).
      if (apart !== null && (await grouped('Repo'))) {
        await until(function () { return q('.ca-board-list .ca-grouphead'); }, 3000, view + ' by repo');
        check('and as close by repo', Math.abs(firstGroup() - apart) < 1.5, firstGroup() + 'px, ' + apart + 'px by status');
        await grouped('None');
        await until(function () { return !q('.ca-board-list .ca-grouphead'); }, 3000, view + ' in no groups');
      }
      var title = q(PANEL);
      if (!title) { note(view + ': nothing shows beside it'); continue; }
      var panel = line(title);
      check(view + '’s panel names what it shows as the page is named, level with it', panel.type === list.type && Math.abs(panel.y - list.y) < 0.6, JSON.stringify([list, panel]));
      check('on one line', title.getBoundingClientRect().height < 30, title.getBoundingClientRect().height + 'px');
      var next = q('.ca-panelhead .is-next');
      check('with nothing drawn behind Next', !!next && getComputedStyle(next).backgroundColor === 'rgba(0, 0, 0, 0)', next && getComputedStyle(next).backgroundColor);
      var head = q('.ca-panelhead'), off = null;
      [1200, 900, 760, 700, 600, 500, 420, 360, 300].forEach(function (w) {
        head.style.width = w + 'px';
        off = off || (offLine() && w + 'px: ' + offLine());
      });
      head.style.width = '700px';
      var g = gaps();
      if (g.between.length > 1) check('its icons are as far from each other, and ⌄ close to what it’s of', Math.max.apply(null, g.between) - Math.min.apply(null, g.between) <= 3 && (g.own === null || g.own < Math.min.apply(null, g.between) / 2), JSON.stringify(g));
      head.style.width = '';
      check('and its buttons on that one line, however narrow, their keys beside them or in their tooltips', !off && !offLine(), off || offLine());
      close('what ' + view + '’s panel shows');
      if (view !== 'Sessions') continue;
      // One with sessions that came of it, which hang from its title.
      var rows = all('.ca-board .ca-lane[id^="row-"]');
      for (var j = 0; j < rows.length && !q('.ca-sessinsp-head > .ca-sessinsp-tree'); j++) {
        var key = rows[j].id.split('::').slice(1).join('::');
        pick(rows[j]);
        await until(function () { return all('.ca-sessinsp').some(function (p) { return p.dataset.showsSession === key; }); }, 5000, 'the panel of ' + key);
      }
      check('a session that started others shows', !!q('.ca-sessinsp-head > .ca-sessinsp-tree'));
      close('what came of a session');
      var thread = threads(q('.ca-sessinsp-head > .ca-sessinsp-tree'));
      check('its thread and each turn off it start at one edge, and each piece reaches over the next', !thread, thread);
      // Its Details opens under the button, which stays where it is, however narrow the panel.
      var info = q('.ca-sessinsp-detailsbtn');
      var was = info.getBoundingClientRect().top;
      info.click();
      await until(function () { return q('.ca-sessinsp-head > .ca-kv'); }, 3000, 'its details');
      check('its Details opens without moving the button', info.getBoundingClientRect().top === was, info.getBoundingClientRect().top + ', ' + was + ' before');
      info.click();
    }
    done();
  } catch (e) {
    stopped(e);
  }
})();
