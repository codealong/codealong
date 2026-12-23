// Checks where a session came from and what came of it in its panel's header (SessionPanel.tsx):
// the one it came from is a line under the title, the ones that came of it are rows under it, each
// with its status; a right-click on one gives that session's menu, and a click shows its panel.
// A session that started several has them in a tree (lineage.ts `cameTree`): those at work,
// waiting on you or with a turn to see in sight, the rest under Show N finished, which opens to them.
// @fixture-run: PREVIEW_WAIT=90000 scripts/preview.sh sessions '' scripts/preview/panel-kin-check.js
// The bar's peek has the same header (SessionHeader.tsx); there a click on one opens it in the peek:
//   PREVIEW_TRANSCRIPT=<key of a session with kin> PREVIEW_WAIT=60000 scripts/preview.sh peek '' scripts/preview/panel-kin-check.js
// A step is noted as skipped where the board has no such session.
(function () {
  var xhr = new XMLHttpRequest();
  xhr.open('GET', './board.json', false);
  xhr.send();
  var board = JSON.parse(xhr.responseText);
  var all = [];
  board.lanes.forEach(function (l) { if (!l.hidden) l.sessions.forEach(function (s) { if (!s.visitor && !s.archived) all.push(s); }); });
  var kids = function (s) { return all.filter(function (x) { return x.origin && x.origin.key === s.key; }); };
  var has = function (key) { return all.some(function (x) { return x.key === key; }); };
  var select = async function (title) {
    for (var i = 0; i < 80; i++) {
      var w = document.createTreeWalker(document.querySelector('.ca-win-body') || document.body, NodeFilter.SHOW_TEXT);
      for (var n = w.nextNode(); n; n = w.nextNode()) {
        if (n.nodeValue.trim() === title && !n.parentElement.closest('.ca-sessinsp')) {
          n.parentElement.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
          await wait(500);
          return true;
        }
      }
      await wait(100);
    }
    return false;
  };
  var head = function () { return (document.querySelector('.ca-sessinsp-title') || {}).textContent; };
  var peek = async function () {
    for (var i = 0; i < 100 && !document.querySelector('.ca-sessinsp-kin'); i++) await wait(100);
    var rows = document.querySelectorAll('.ca-reply .ca-sessinsp-kids .ca-sessinsp-kin');
    var parent = document.querySelector('.ca-reply .ca-sessinsp-kin.is-parent');
    check('the peek has the panel’s header', !!document.querySelector('.ca-reply .ca-sessinsp-head .ca-sessinsp-title') && !!document.querySelector('.ca-reply .ca-sessinsp-meta'));
    var tools = document.querySelector('.ca-reply .ca-sessinsp-tools').getBoundingClientRect();
    var name = document.querySelector('.ca-reply .ca-sessinsp-title').getBoundingClientRect();
    check('its title is beside the buttons', tools.top < name.bottom && name.right <= tools.left + 1, Math.round(name.width) + ' wide');
    var open = document.querySelector('.ca-reply .ca-sessinsp-tools .ca-split-main span');
    check('and the open button’s words fit', !open || open.scrollWidth <= open.clientWidth, open ? open.textContent : 'no split button');
    check('with the sessions around it', rows.length > 0 || !!parent, (parent ? 'from: ' + parent.textContent + ' ' : '') + rows.length + ' rows');
    var row = rows[0] || parent;
    if (!row) return done();
    rightClick(row, { clientX: 30, clientY: 30 });
    await wait(400);
    var items = (window.__menu() || []).map(function (x) { return x[0]; });
    check('a right-click gives its menu', items.indexOf('Pin to desktop') >= 0, items.length + ' items');
    var title = row.querySelector('.ca-sessinsp-kin-title').textContent;
    var want = all.find(function (x) { return x.title === title; });
    row.click();
    await wait(400);
    var opened = window.__calls.filter(function (c) { return c[0] === 'peek_open'; });
    check('a click opens it in the peek', opened.length === 1 && !!want && opened[0][1].key === want.key, JSON.stringify(opened.map(function (c) { return c[1].key; })));
    done();
  };
  var run = async function () {
    if (window.__CODEALONG_PEEK__) return peek();
    // One that came of another and had one come of it.
    var mid = all.find(function (s) { return s.origin && has(s.origin.key) && kids(s).length > 0; });
    if (!mid || !(await select(mid.title))) note('a session between two skipped');
    else {
      var parent = document.querySelector('.ca-sessinsp-kin.is-parent');
      var rows = document.querySelectorAll('.ca-sessinsp-kids .ca-sessinsp-kin');
      var title = document.querySelector('.ca-panelhead .ca-sessinsp-title').getBoundingClientRect();
      check('the one it came from is first under the title', !!parent && parent.getBoundingClientRect().top >= title.bottom && parent.getBoundingClientRect().bottom <= document.querySelector('.ca-sessinsp-meta').getBoundingClientRect().top + 1, parent && parent.textContent);
      check('the latest that came of it is under it, with its status', rows.length === 1 && !!rows[0].querySelector('.ca-glyph'), rows.length + ' rows');
      var tools = document.querySelector('.ca-sessinsp-tools').getBoundingClientRect();
      var from = parent.getBoundingClientRect();
      check('beside the ways to open it', tools.top < from.bottom && from.right <= tools.left + 1, Math.round(from.width) + ' wide');
      check('the chips are gone', !document.querySelector('.ca-sessinsp-links .ca-sessinsp-kin'));
      var row = rows[0];
      rightClick(row, { clientX: 30, clientY: 30 });
      await wait(400);
      var items = (window.__menu() || []).map(function (x) { return x[0]; });
      check('a right-click gives its menu', items.indexOf('Pin to desktop') >= 0 && items.some(function (x) { return /^Rename/.test(x); }), items.length + ' items');
      var name = row.querySelector('.ca-sessinsp-kin-title').textContent;
      row.click();
      await wait(600);
      check('a click shows it', head() === name, head());
      var back = document.querySelector('.ca-sessinsp-kin.is-parent');
      check('and it names the one it came of', !!back && back.textContent.indexOf(mid.title.slice(0, 20)) >= 0, back && back.textContent);
    }
    // One that started many.
    var many = all.find(function (s) { return kids(s).length > 1; });
    if (!many || !(await select(many.title))) note('a session with several skipped');
    else {
      var shownRows = function () { return document.querySelectorAll('.ca-sessinsp-kids .ca-sessinsp-kin'); };
      var more = function () { return document.querySelector('.ca-sessinsp-kids-more'); };
      var inSight = kids(many).filter(function (s) { return ['needs', 'error', 'working', 'unread'].indexOf(s.status) >= 0; });
      var folded = kids(many).length - inSight.length;
      check('those at work, waiting on you or with a turn to see are in the tree', shownRows().length === inSight.length && inSight.length > 0, shownRows().length + ' / ' + inSight.length);
      check('the rest, finished, fold under Show N finished', folded === 0 ? !more() : !!more() && more().textContent.trim() === 'Show ' + folded + ' finished', more() && more().textContent);
      check('each but the last goes on down to the next', Array.prototype.slice.call(document.querySelectorAll('.ca-sessinsp-kids .ca-sessinsp-kid'), 0, -1).every(function (k) { return k.classList.contains('goes-on'); }));
      if (more()) {
        more().click();
        await wait(300);
        check('which opens to them all', shownRows().length === kids(many).length);
        more().click();
        await wait(300);
        check('and puts them away again', shownRows().length === inSight.length);
      }
    }
    done();
  };
  setTimeout(function () { run().catch(stopped); }, 1500);
})();
