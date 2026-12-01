// Checks the Open in menus (editors.ts, App.tsx): a worktree's right-click menu, on its heading in
// Sessions grouped by worktree, has Open in <your editor> and an Open in submenu of the other
// editors installed, a session's in
// Sessions has Open folder in with your terminal and every editor, yours first, and the worktree's
// Open button lists the editors too, each with its app's icon. Picking one opens the folder there
// (`l|editor|<id>`; the terminal, a new one in the session's folder, `s|<key>|terminal`). The
// session's header has the same under its Open button, the terminal's saying which folder.
// Needs two or more editors installed, and a PREVIEW_BIN built with editors.rs if the shared
// build predates it.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/open-in-check.js
(function () {
  var opens = function () { return window.__calls.filter(function (c) { return c[0] === 'open_target'; }).map(function (c) { return c[1].targetId; }); };
  var labels = menuLabels;
  var lastItems = function () { var m = window.__calls.filter(function (c) { return c[0] === 'plugin:menu|new'; }).pop(); return m ? m[1].options.items : []; };
  var pick = function (label) { var m = window.__menu().filter(function (x) { return x[0] === label; })[0]; if (m) m[1](); return !!m; };
  var board;

  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.setItem('codealong.sessionGroup', 'worktree');
  var heading = function () { return document.querySelector('.ca-board .ca-grouphead.is-worktree-head'); };

  var down = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };

  say('open-in check: waiting for the board');
  fetch('board.json')
    .then(function (r) { return r.json(); })
    .then(function (b) {
      board = b.apps;
      check('the board lists the editors installed here', (board.editors || []).length >= 2, JSON.stringify(board.editors));
      // The icons come a moment after the board: a menu shown before has none yet.
      return until(function () { return heading() && window.__calls.some(function (c) { return c[0] === 'editor_icons'; }); }, 20000).then(function () { return wait(500); });
    })
    .then(function () {
      var others = board.editors.filter(function (e) { return e.id !== board.editorId; });
      rightClick(heading());
      return wait(200).then(function () {
        var l = labels();
        check('a worktree opens in your editor', l.indexOf('Open in ' + board.editor) >= 0, l.slice(0, 6).join(' | '));
        var sub = l.filter(function (x) { return x.indexOf('Open in › ') === 0; });
        check('and in the others from Open in', sub.join('|') === others.map(function (e) { return 'Open in › ' + e.name; }).join('|'), sub.join(' | '));
        var sub0 = lastItems().filter(function (i) { return i.text === 'Open in'; })[0];
        var icon = sub0 && sub0.items[0].icon;
        check('each with its app icon', icon && icon.width === 36 && icon.rgba.length === 36 * 36 * 4, icon ? icon.width + ' ' + icon.rgba.length : 'none');
        pick('Open in › ' + others[0].name);
        return wait(100).then(function () {
          check('picking one opens the folder there', opens().pop() === 'l|editor|' + others[0].id, opens().join());
        });
      });
    })
    .then(function () {
      // The worktree's panel, its heading selected: its Open button's menu has them after Open in
      // <yours>.
      down(heading());
      return until(function () { return document.querySelector('.ca-insp:not(.ca-sessinsp) .ca-split-caret'); }, 5000).then(function () {
        document.querySelector('.ca-insp:not(.ca-sessinsp) .ca-split-caret').click();
        return wait(100).then(function () {
          var items = Array.prototype.map.call(document.querySelectorAll('.ca-openin .ca-menu-item .ca-menu-label > span:first-child'), function (e) { return e.textContent; });
          var at = items.indexOf('Open in ' + board.editor);
          var next = items.slice(at + 1, at + board.editors.length);
          check('the Open button lists the other editors after yours', at >= 0 && next.every(function (x) { return x.indexOf('Open in ') === 0; }) && next.length === board.editors.length - 1, items.join(' | '));
          var imgs = document.querySelectorAll('.ca-openin .ca-menu-item img.ca-appicon');
          check('with their app icons', imgs.length === board.editors.length && Array.prototype.every.call(imgs, function (i) { return i.src.indexOf('data:image/png') === 0; }), imgs.length + ' icons');
        });
      });
    })
    .then(function () {
      // A session: its row in Sessions, picked in the sidebar.
      var nav = Array.prototype.filter.call(document.querySelectorAll('.ca-side .ca-nav'), function (b) { return b.textContent.indexOf('Sessions') === 0; })[0];
      nav.click();
      return until(function () { return document.querySelector('.ca-board .ca-lane.is-agent'); }, 5000);
    })
    .then(function () {
      rightClick(document.querySelector('.ca-board .ca-lane.is-agent'));
      return wait(200).then(function () {
        var l = labels();
        var sub = l.filter(function (x) { return x.indexOf('Open folder in › ') === 0; });
        var all = [board.terminal, board.editor].concat(board.editors.filter(function (e) { return e.id !== board.editorId; }).map(function (e) { return e.name; }));
        check('a session opens its folder in your terminal and any editor, yours first', sub.join('|') === all.map(function (n) { return 'Open folder in › ' + n; }).join('|'), sub.join(' | '));
        // Open folder in follows the session's own open (and Resume in / Carry on in when stopped).
        var top = lastItems();
        var at = top.findIndex(function (i) { return i.text === 'Open folder in'; });
        var afterOpen = !!top[0] && !!top[0].text && !top[0].items && (at === 1 || (at === 2 && !!top[1].items && (top[1].text === 'Resume in' || top[1].text === 'Carry on in')));
        check('after the session’s own open', afterOpen, top.slice(0, 4).map(function (i) { return i.text || '-'; }).join(' | '));
        pick(sub[sub.length - 1]);
        return wait(100).then(function () {
          var last = board.editors.filter(function (e) { return e.name === all[all.length - 1]; })[0];
          check('it opens there', opens().pop() === 'l|editor|' + (last && last.id), opens().join());
          rightClick(document.querySelector('.ca-board .ca-lane.is-agent'));
          return wait(200);
        }).then(function () {
          pick(sub[0]);
          return wait(100);
        }).then(function () {
          check('the terminal’s is a new terminal in the session’s folder', /^s\|.+\|terminal$/.test(opens().pop() || ''), opens().join());
        });
      });
    })
    .then(function () {
      // The session's panel: its header's Open button lists the same under the ways to open it.
      down(document.querySelector('.ca-board .ca-lane.is-agent'));
      document.querySelector('.ca-board .ca-lane.is-agent').click();
      return until(function () { return document.querySelector('.ca-sessinsp .ca-split-caret'); }, 5000).then(function () {
        document.querySelector('.ca-sessinsp .ca-split-caret').click();
        return wait(100).then(function () {
          var rows = Array.prototype.map.call(document.querySelectorAll('.ca-sessinsp .ca-openin .ca-menu-item'), function (e) {
            var d = e.querySelector('.ca-menu-detail');
            return [e.querySelector('.ca-menu-label > span:first-child').textContent, d ? d.textContent : ''];
          });
          var at = rows.map(function (r) { return r[0]; }).indexOf('Open folder in ' + board.terminal);
          check('the header’s Open button has the terminal before the editors', at >= 0 && rows[at + 1] && rows[at + 1][0] === 'Open folder in ' + board.editor, rows.map(function (r) { return r[0]; }).join(' | '));
          check('saying which folder', at >= 0 && /^[~\/]/.test(rows[at][1]) && rows[at][1].length <= 44, at >= 0 ? rows[at][1] : '');
          var menu = document.querySelector('.ca-sessinsp .ca-openin .ca-menu').getBoundingClientRect();
          var panel = document.querySelector('.ca-sessinsp').getBoundingClientRect();
          check('and the menu keeps inside the panel', menu.left >= panel.left && menu.right <= panel.right, Math.round(menu.left) + '–' + Math.round(menu.right) + ' in ' + Math.round(panel.left) + '–' + Math.round(panel.right));
          var item = document.querySelectorAll('.ca-sessinsp .ca-openin .ca-menu-item')[at];
          if (item) item.click();
          return wait(100).then(function () {
            check('and opens one there', /^s\|.+\|terminal$/.test(opens().pop() || ''), opens().join());
          });
        });
      });
    })
    .catch(function (e) { check('ran', false, String(e)); })
    .then(done);
})();
