// The sessions behind a PR or a todo, or in a worktree, in its panel (PanelSession.tsx `PanelSessions`). In PRs: the
// header is short, so the tabs start near the panel's top; the worktree that holds the PR is on the
// line of where it comes from, and under the header are its sessions, a line each, the primary one
// first and marked, each naming its worktree only where that's another, with what's finished folded
// under Show N finished; the chevron beside the title opens the details, which stay open for the
// next PR until it's pressed again; the button beside it, and ⇧⌘F, expand the panel to the whole
// window and back. In Todo: the same lines, with Link after them, under one line of its labels, due
// date and waits. In Sessions: a worktree's panel has the same lines under its Sessions heading,
// none naming it; a click on one shows it in place of the worktree, and one that only worked there
// shows where it lives. A session's chip on the PR's or todo's row (on two lines) says its title, with
// its account on hover, as its line in the panel does.
// @fixture-run: scripts/preview.sh prs '' scripts/preview/panel-places-check.js
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/panel-places-check.js
// @fixture-run: PREVIEW_TODOS=scripts/preview/todos-sample.json scripts/preview.sh todo '' scripts/preview/panel-places-check.js
(function () {
  localStorage.removeItem('codealong.prDetailsOpen');
  localStorage.removeItem('codealong.prPanelMax');
  localStorage.setItem('codealong.prRows', 'two');
  localStorage.setItem('codealong.todoRows', 'two');
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  };
  var key = function (init) { window.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  var shown = function (el) { return !!el && el.getClientRects().length > 0; };
  // The rows whose PR has sessions on this Mac, which its panel lists.
  var prRows = function () { return all('.ca-prrow').filter(function (r) { return !!q('.ca-prrow-agents', r); }); };
  // Whether each session chip says its title, and on hover its title, then its account (harness).
  var named = function (chips) {
    return chips.length > 0 && chips.every(function (c) {
      var title = q('.ca-sesschip-title', c);
      var lines = (c.getAttribute('title') || '').split('\n');
      return c.classList.contains('ca-sesschip') && !!title && title.textContent !== '' && lines[0] === title.textContent && /^\S+ \(.+\) · /.test(lines[1] || '');
    });
  };
  var sayChips = function (chips) { return chips.map(function (c) { return c.textContent + ' [' + (c.getAttribute('title') || '').split('\n').slice(0, 2).join(' / ') + ']'; }).join(' | '); };
  // The sessions' lines in a panel, those that name one, and the title each says.
  var linesOf = function (panel) { return all('.ca-psline', panel).filter(function (l) { return !!q('.ca-sessinsp-kin', l); }); };
  var titled = function (l) { return q('.ca-sessinsp-kin-title', l).textContent; };
  var sayLines = function (ls) { return ls.map(function (l) { return l.textContent; }).join(' | '); };
  // Whether each line says its title, and on hover its title, then its account (harness).
  var linesNamed = function (ls) {
    return ls.length > 0 && ls.every(function (l) {
      var tip = q('.ca-sessinsp-kin', l).title.split('\n');
      return titled(l) !== '' && tip[0] === titled(l) && /^\S+ \(.+\) · /.test(tip[1] || '');
    });
  };
  // Whether the primary session, if one is marked, is the first line, hanging from none.
  var primaryLeads = function (ls) {
    var marked = ls.filter(function (l) { return !!q('.ca-psline-primary', l); });
    return marked.length === 0 || (marked.length === 1 && ls[0] === marked[0] && !q('.ca-sessinsp-elbow', ls[0]));
  };
  // No line names the worktree the header's line says, as `home` does by its tooltip's path.
  var saidOnce = function (ls, home) {
    var path = home ? home.title.replace(/^Show [^:]+: /, '').split('\n')[0] : null;
    return ls.every(function (l) { var at = q('.ca-sessinsp-lane', l); return at ? !path || at.title.indexOf(path) !== 0 : !!home; });
  };
  // The fold under a panel's lines lists the finished ones and puts them away again.
  var folds = function (panel) {
    var fold = q('.ca-sessinsp-kids-more', panel());
    if (!fold) return note('nothing finished in this panel to fold'), Promise.resolve();
    var before = linesOf(panel()).length;
    var n = Number((/^Show (\d+) finished$/.exec(fold.textContent) || [])[1]);
    check('what’s finished is folded, counted', n > 0, fold.textContent);
    press(fold);
    return until(function () { return fold.textContent === 'Hide finished'; }, 3000, 'the finished ones').then(function () {
      check('a click lists it', linesOf(panel()).length === before + n, linesOf(panel()).length + ' lines, ' + before + ' and ' + n);
      press(fold);
      return until(function () { return fold.textContent !== 'Hide finished'; }, 3000, 'the fold').then(function () { check('and another puts it away', linesOf(panel()).length === before); });
    });
  };

  // Every PR's primary session leads its lines (lineage.ts `workTree`); the PRs whose
  // sessions are over several worktrees are the ones that tell.
  var primaries = function (rows) {
    var marked = 0;
    var apart = 0;
    var wrong = [];
    var step = function (i) {
      if (i >= Math.min(rows.length, 30)) return null;
      press(rows[i]);
      return wait(200).then(function () {
        var ls = linesOf(q('.ca-prinsp-head'));
        if (ls.some(function (l) { return !!q('.ca-psline-primary', l); })) {
          marked++;
          if (ls.some(function (l) { return !!q('.ca-sessinsp-lane', l); })) apart++;
          if (!primaryLeads(ls)) wrong.push(q('.ca-prinsp-head .ca-insp-call').textContent);
        }
        return step(i + 1);
      });
    };
    return Promise.resolve(step(0)).then(function () {
      if (marked === 0) return note('no PR here has a primary session marked');
      if (apart === 0) note('no PR with a primary has sessions over several worktrees');
      check('a PR’s primary session is its first line', wrong.length === 0, marked + ' with one, ' + apart + ' over several worktrees' + (wrong.length ? '; not first in ' + wrong.join(', ') : ''));
    });
  };

  var prs = function () {
    var rows = prRows();
    if (rows.length === 0) return stopped('no PR on this board has a session on this Mac');
    var rowChips = all('.ca-prrow-agents > .ca-chip:not(.ca-chip--more)', rows[0]);
    check('a PR’s row names its sessions by their titles', named(rowChips), sayChips(rowChips));
    var fit = q('.ca-prrow-fit', rows[0]).getBoundingClientRect();
    check('and they keep inside the row’s line', rowChips.every(function (c) { return c.getBoundingClientRect().right <= fit.right + 1; }));
    return primaries(rows)
      .then(function () {
        press(rows[0]);
        return until(function () { return linesOf(q('.ca-prinsp-head')).length > 0; }, 5000, 'the PR panel’s sessions');
      })
      .then(function () {
        var head = q('.ca-prinsp-head');
        var ls = linesOf(head);
        check('its sessions are a line each, saying their titles, with the account on hover', linesNamed(ls), sayLines(ls));
        check('none is a chip', all('.ca-sesschip, .ca-wtchip', head).length === 0);
        var home = q('.ca-prinsp-meta .ca-sessinsp-lane');
        check('the worktree that holds it is on the line of where it comes from, and not said again', saidOnce(ls, home), (home ? home.textContent : 'none holds it') + ': ' + sayLines(ls));
        var panel = q('.ca-prpanel').getBoundingClientRect();
        var tabs = q('.ca-prtabs').getBoundingClientRect();
        check('the tabs start near the panel’s top', tabs.top - panel.top < 360, Math.round(tabs.top - panel.top) + 'px down');
        return folds(function () { return q('.ca-prinsp-head'); });
      })
      .then(function () {
        var sessions = linesOf(q('.ca-prinsp-head')).length;
        press(q('.ca-prinsp-head .ca-detailsbtn'));
        return until(function () { return q('.ca-prinsp .ca-prinsp-kv'); }, 3000, 'the details').then(function () {
          check('its sessions stay as they were with its details open', linesOf(q('.ca-prinsp-head')).length === sessions);
          check('the button says they’re open', q('.ca-prinsp-head .ca-detailsbtn').getAttribute('aria-expanded') === 'true');
        });
      })
      .then(function () {
        var next = all('.ca-prrow').filter(function (r) { return !r.classList.contains('is-selected') && r.getAttribute('aria-selected') !== 'true'; })[0];
        if (!next) {
          note('no second PR to go on to');
          return null;
        }
        press(next);
        return wait(300).then(function () {
          check('the next PR opens with its details open', !!q('.ca-prinsp-head.is-open'));
          press(q('.ca-prinsp-head .ca-detailsbtn'));
          return wait(100);
        });
      })
      .then(function () {
        check('closing them closes them', !q('.ca-prinsp-head.is-open'));
        var max = q('.ca-prinsp-tools [aria-label="Expand to the window"]');
        check('PRs offers the whole window', !!max);
        if (!max) return null;
        press(max);
        return until(function () { return q('.ca-win-body.is-panel-max'); }, 3000, 'the panel taking the window').then(function () {
          var w = q('.ca-prpanel').getBoundingClientRect().width;
          // Less the card's gutters either side (App.css), 8px each.
          check('the panel takes the window’s width', w > window.innerWidth - 20, Math.round(w) + ' of ' + window.innerWidth);
          check('the list and the sidebar step aside', !shown(q('.ca-board')) && !shown(q('.ca-side')));
          key({ key: 'F', code: 'KeyF', metaKey: true, shiftKey: true });
          return wait(100);
        }).then(function () {
          check('⇧⌘F gives the list back', !q('.ca-win-body.is-panel-max') && shown(q('.ca-board')));
          key({ key: 'F', code: 'KeyF', metaKey: true, shiftKey: true });
          return wait(100);
        }).then(function () {
          check('and takes the window again', !!q('.ca-win-body.is-panel-max'));
          press(q('.ca-prinsp-tools [aria-label="Show the list"]'));
          return wait(100);
        }).then(function () {
          check('its button gives the list back', !q('.ca-win-body.is-panel-max'));
          // At the narrowest the panel gets, its header still keeps to its width.
          q('.ca-win-body').style.setProperty('--panel-w', '300px');
          return wait(100);
        }).then(function () {
          var body = q('.ca-prpanel-body');
          var meta = q('.ca-prinsp-meta');
          check('the panel is 300px wide', Math.abs(q('.ca-prpanel').getBoundingClientRect().width - 300) < 2, String(q('.ca-prpanel').getBoundingClientRect().width));
          check('at 300px nothing in it scrolls sideways', body.scrollWidth <= body.clientWidth + 1, body.scrollWidth + ' in ' + body.clientWidth);
          var last = Math.max.apply(null, Array.prototype.map.call(meta.children, function (c) { return c.getBoundingClientRect().right; }));
          check('and where it comes from fits, on another line rather than cut off', meta.getBoundingClientRect().right <= body.getBoundingClientRect().right + 1 && last <= meta.getBoundingClientRect().right + 1, Math.round(last) + ' in ' + Math.round(meta.getBoundingClientRect().right));
        });
      });
  };

  var todos = function () {
    var rowChips = all('.ca-todorow .ca-chips > .ca-chip').filter(function (c) { return !!q('.ca-sesschip-title', c) || c.classList.contains('ca-sesschip'); });
    if (rowChips.length > 0) check('a todo’s row names its sessions by their titles', named(rowChips), sayChips(rowChips));
    else note('no todo row here has a session');
    press(q('.ca-todorow'));
    var head = function () { return q('.ca-todoinsp-head'); };
    return until(function () { return q('.ca-todofields', head()); }, 5000, 'the todo’s panel')
      .then(function () {
        var ls = linesOf(head());
        if (ls.length === 0) return stopped('the sample’s first todo has no session on this board');
        check('its sessions are lines in its header, as a PR’s are', linesNamed(ls), sayLines(ls));
        check('its primary session’s says so, first', ls.filter(function (l) { return !!q('.ca-psline-primary', l); }).length === 1 && primaryLeads(ls), sayLines(ls));
        var home = q('.ca-todoinsp-meta .ca-sessinsp-lane');
        check('its worktree is on the line of where it stands, and not said again', !!home && saidOnce(ls, home), (home ? home.textContent : 'none') + ': ' + sayLines(ls));
        var link = q('.ca-pslines-link', head());
        check('with Link after them', !!link && link.textContent === 'Link');
        var fields = q('.ca-todofields', head());
        check('its labels, due date and Add are one line over them', all('.ca-labelchip', fields).length >= 3 && !!(fields.compareDocumentPosition(ls[0]) & Node.DOCUMENT_POSITION_FOLLOWING), all('.ca-labelchip', fields).map(function (c) { return c.textContent; }).join(' | '));
        check('with no section of their own', all('.ca-todoinsp .ca-insp-sec > .ca-label').map(function (h) { return h.textContent; }).join('|') === 'Description', all('.ca-todoinsp .ca-insp-sec > .ca-label').map(function (h) { return h.textContent; }).join('|'));
        return folds(head);
      });
  };

  // A worktree with a session that lives in another, in its panel from one of its own.
  var worktree = function () {
    var insp = function () { return q('.ca-laneinsp'); };
    var title = function () { var h = q('.ca-sessinsp .ca-sessinsp-title'); return h ? h.textContent : null; };
    var visitorIn = function (l) { return l.sessions.filter(function (s) { return s.visitor && !s.archived; })[0]; };
    var lane, own, visitor;
    // Its panel, in place of its own session's.
    var open = function () {
      window.__emit('reveal', { kind: 'session', laneId: lane.id, key: own.key });
      return until(function () { return title() === own.title && q('.ca-sessinsp .ca-sessinsp-lane'); }, 5000, 'its own session’s panel')
        .then(function (at) { at.click(); return until(insp, 5000, 'the worktree’s panel'); });
    };
    return window.__TAURI_INTERNALS__.invoke('get_board')
      .then(function (board) {
        lane = board.lanes.filter(function (l) { return visitorIn(l) && l.sessions.some(function (s) { return !s.visitor && !s.archived; }); })[0];
        if (!lane) return stopped('no worktree here has a session that lives in another');
        visitor = visitorIn(lane);
        own = lane.sessions.filter(function (s) { return !s.visitor && !s.archived; })[0];
        return open();
      })
      .then(function () {
        var ls = linesOf(insp());
        check('a worktree’s sessions are the same lines', linesNamed(ls), sayLines(ls));
        check('none naming the worktree the panel is of', all('.ca-psline .ca-sessinsp-lane', insp()).length === 0, sayLines(ls));
        var fold = q('.ca-sessinsp-kids-more', insp());
        var n = fold ? Number((/\d+/.exec(fold.textContent) || ['0'])[0]) : 0;
        var head = all('.ca-insp-sec > .ca-label', insp()).filter(function (h) { return h.textContent.indexOf('Sessions') === 0; })[0];
        check('its heading counts them, the finished ones too', !!head && head.textContent === 'Sessions · ' + (ls.length + n), (head ? head.textContent : 'none') + ', ' + ls.length + ' and ' + n);
        press(ls.filter(function (l) { return titled(l) === own.title; })[0].querySelector('.ca-sessinsp-kin'));
        return until(function () { return !insp() && title() === own.title; }, 5000, 'the session in place of its worktree');
      })
      .then(function () {
        check('a click on one shows it in place of the worktree, the one it was opened from too', true);
        return open();
      })
      .then(function () {
        var fold = q('.ca-sessinsp-kids-more[aria-expanded="false"]', insp());
        if (fold) press(fold);
        return until(function () { return linesOf(insp()).filter(function (l) { return titled(l) === visitor.title; })[0]; }, 3000, 'the visitor’s line');
      })
      .then(function (l) {
        check('one that lives elsewhere says less', l.classList.contains('is-visitor'), l.className);
        press(q('.ca-sessinsp-kin', l));
        return until(function () { return !insp() && title() === visitor.title; }, 5000, 'the visitor’s panel');
      })
      .then(function () {
        var row = q('[role="option"][aria-selected="true"]');
        check('and shows where it lives, its own row selected', !!row && row.textContent.indexOf(visitor.title) >= 0, row ? row.textContent : 'no row selected');
      });
  };

  say('panel places check: waiting for the list');
  until(function () { return prRows().length > 0 || q('.ca-todorow') || q('.ca-agentrow-line1') || null; }, 20000, 'a PR with sessions, a todo or a session')
    .then(function () { return prRows().length > 0 ? prs() : q('.ca-todorow') ? todos() : worktree(); })
    .then(done)
    .catch(stopped);
})();
