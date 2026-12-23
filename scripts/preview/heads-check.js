// Checks a page's title and its panel's read across: in every view one size and weight, on one
// line at one height, however wide the panel is and whatever is said under the title
// (ListBar.css, PanelHead.css), and that Next is as quiet as the actions beside it, with nothing
// drawn behind it (asked 2026-12-23).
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
        row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
        await until(function () { return q(PANEL); }, 5000, view + '’s panel');
      }
      var list = line(q(LIST));
      first = first || list;
      check(view + ' is named at one size, at one height, as every page is', list.type === first.type && Math.abs(list.y - first.y) < 0.6, JSON.stringify([first, list]));
      var title = q(PANEL);
      if (!title) { note(view + ': nothing shows beside it'); continue; }
      var panel = line(title);
      check(view + '’s panel names what it shows as the page is named, level with it', panel.type === list.type && Math.abs(panel.y - list.y) < 0.6, JSON.stringify([list, panel]));
      check('on one line', title.getBoundingClientRect().height < 30, title.getBoundingClientRect().height + 'px');
      var next = q('.ca-panelhead .is-next');
      check('with nothing drawn behind Next', !!next && getComputedStyle(next).backgroundColor === 'rgba(0, 0, 0, 0)', next && getComputedStyle(next).backgroundColor);
    }
    done();
  } catch (e) {
    stopped(e);
  }
})();
