// Checks a page's title and its panel's read across: in every view one size and weight, on one
// line at one height, however wide the panel is and whatever is said under the title
// (ListBar.css, PanelHead.css), that Next is as quiet as the actions beside it, with nothing
// drawn behind it, and that what's under a title comes close under it, a session's helpers above
// all, and a list's first group under the page's, with little room over either (asked 2026-12-23).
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
  // The room over the title and from its line to the first words or glyph at the panel's left under
  // it, and between the head's keys and the ways to open it, which are at the right.
  var spacing = function () {
    var head = q('.ca-panelhead'), body = head.nextElementSibling;
    var title = q(PANEL).getBoundingClientRect(), left = head.getBoundingClientRect().left;
    var tops = all('*', body).filter(function (el) {
      var says = el.tagName.toLowerCase() === 'svg' || [].some.call(el.childNodes, function (n) { return n.nodeType === 3 && n.nodeValue.trim(); });
      var r = el.getBoundingClientRect();
      return says && r.width > 1 && r.height > 1 && r.left < left + 80;
    }).map(function (el) { return el.getBoundingClientRect().top; });
    var tools = q('.ca-sessinsp-tools, .ca-prinsp-tools', body);
    var keys = all('kbd', head).filter(function (k) { return k.getClientRects().length; }).map(function (k) { return k.getBoundingClientRect().bottom; });
    return {
      over: title.top - head.getBoundingClientRect().top,
      under: Math.min.apply(null, tops) - title.bottom,
      tools: tools && keys.length ? tools.getBoundingClientRect().top - Math.max.apply(null, keys) : null,
    };
  };
  var close = function (what) {
    var s = spacing();
    check(what + ' comes close under its title, with little room over it', s.under >= 1 && s.under <= 12 && s.over <= 14.5, JSON.stringify(s));
    check('and its buttons clear of the head’s keys', s.tools === null || s.tools >= 4, JSON.stringify(s));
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
      // The first group's heading has the page's head over it, not the room between two groups.
      var heading = q('.ca-board-list [role="heading"] .ca-bay-count');
      if (heading) {
        var gap = heading.getBoundingClientRect().top - q(LIST).getBoundingClientRect().bottom;
        check(view + '’s first group comes close under it', gap >= 6 && gap <= 18, gap + 'px');
      }
      var title = q(PANEL);
      if (!title) { note(view + ': nothing shows beside it'); continue; }
      var panel = line(title);
      check(view + '’s panel names what it shows as the page is named, level with it', panel.type === list.type && Math.abs(panel.y - list.y) < 0.6, JSON.stringify([list, panel]));
      check('on one line', title.getBoundingClientRect().height < 30, title.getBoundingClientRect().height + 'px');
      var next = q('.ca-panelhead .is-next');
      check('with nothing drawn behind Next', !!next && getComputedStyle(next).backgroundColor === 'rgba(0, 0, 0, 0)', next && getComputedStyle(next).backgroundColor);
      close('what ' + view + '’s panel shows');
      if (view !== 'Sessions') continue;
      // One with sessions that came of it, which hang from its title.
      var rows = all('.ca-board .ca-lane[id^="row-"]');
      for (var j = 0; j < rows.length && !q('.ca-sessinsp-head > .ca-sessinsp-tree'); j++) {
        pick(rows[j]);
        await wait(150);
      }
      check('a session that started others shows', !!q('.ca-sessinsp-head > .ca-sessinsp-tree'));
      close('what came of a session');
    }
    done();
  } catch (e) {
    stopped(e);
  }
})();
