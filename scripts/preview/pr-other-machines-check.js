// The sessions on your other Macs that worked on a PR, on its row and in its panel beside this
// Mac's (boardLists.ts `prRowOf`, from the devices view's `prSessions`, peerfeed.rs
// `pr_sessions_for_windows`): each naming its worktree there after that Mac, in its color, and what's
// finished a click away. The
// preview's devices stub has those Macs say their copies of the board's worktrees worked on the
// PRs the board's sessions in them did.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh prs '' scripts/preview/pr-other-machines-check.js
(function () {
  localStorage.removeItem('codealong.prDetailsOpen');
  localStorage.setItem('codealong.prRows', 'two');
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  };
  var rowOf = function (pr) {
    return all('.ca-prrow').filter(function (r) { var n = q('.ca-prrow-num', r); return n && n.textContent === '#' + pr.number && q('.ca-lane-headline', r).textContent === pr.title; })[0];
  };

  say('PR sessions on other machines check: waiting for the list');
  Promise.all([window.__TAURI_INTERNALS__.invoke('get_board'), window.__TAURI_INTERNALS__.invoke('devices')])
    .then(function (got) {
      var board = got[0];
      var view = got[1];
      if (!view.enabled) return stopped('run it with PREVIEW_DEVICES=scripts/preview/devices-sample.json');
      // The PR with sessions on the most machines, so one on both of the sample's says each apart.
      var spread = function (p) { return new Set((view.prSessions[p.key.toLowerCase()] || []).map(function (x) { return x.lane.split(':')[0]; })).size; };
      var pr = (board.prs || []).filter(function (p) { return spread(p) > 0; }).sort(function (a, b) { return spread(b) - spread(a); })[0];
      if (!pr) return stopped('no PR here has a session in the worktrees the sample puts on another Mac');
      var there = view.prSessions[pr.key.toLowerCase()];
      var laneOf = function (lanes, id) { return lanes.filter(function (l) { return l.id === id; })[0]; };
      // The machines it has sessions on, each with how many: the sample's two can both have some.
      var machines = {};
      there.forEach(function (x) { var name = laneOf(view.lanes, x.lane).device.name; machines[name] = (machines[name] || 0) + 1; });
      var names = Object.keys(machines);
      // A worktree's name says the machine it's on first (`On Mac mini: /path`).
      var on = function (el, name) { return !!el && (el.getAttribute('title') || '').indexOf('On ' + name + ': ') === 0; };
      return until(function () { return rowOf(pr); }, 20000, 'the row of #' + pr.number)
        .then(function (row) {
          var more = q('.ca-prrow-agents .ca-chip--more', row);
          var named = (more && more.getAttribute('title')) || '';
          var counted = all('.ca-prrow-agents > .ca-chip:not(.ca-chip--more)', row).length + (more ? Number((more.textContent.match(/\d+/) || ['0'])[0]) : 0);
          check('its row counts the other machines’ sessions with this one’s', counted === pr.sessions.length + there.length, counted + ' of ' + (pr.sessions.length + there.length) + (named ? ' (' + named.replace(/\n/g, ' | ') + ')' : ''));
          press(row);
          // The panel of the PR clicked, not the one it showed before.
          return until(function () {
            var head = q('.ca-prinsp-head');
            return head && head.textContent.indexOf(pr.title) >= 0 && q('.ca-pslines', head);
          }, 5000, 'the panel of #' + pr.number + ' with its sessions');
        })
        .then(function (list) {
          check('its sessions are named for what they are', q('[role="list"]', list).getAttribute('aria-label') === 'Its sessions', q('[role="list"]', list).getAttribute('aria-label'));
          var fold = q('.ca-sessinsp-kids-more', list);
          if (!fold) return list;
          fold.click();
          return until(function () { return fold.getAttribute('aria-expanded') === 'true'; }, 3000, 'the finished ones').then(function () { return list; });
        })
        .then(function (list) {
          var lines = all('.ca-psline', list);
          var titled = function (l) { return q('.ca-sessinsp-kin', l) ? q('.ca-sessinsp-kin', l).title : ''; };
          var says = lines.map(function (l) { return l.textContent; }).join(' | ');
          var away = [];
          names.forEach(function (name) {
            var theirs = lines.filter(function (l) { return titled(l) && on(q('.ca-sessinsp-lane', l), name); });
            away = away.concat(theirs);
            check('its panel lists the sessions ' + name + ' says worked on it', theirs.length === machines[name], theirs.length + ' lines, ' + machines[name] + ' sessions: ' + says);
            check('each naming ' + name + ', in its color, before its worktree', theirs.length > 0 && theirs.every(function (l) { return !!q('.ca-sessinsp-lane > .ca-labeldot', l) && q('.ca-lanename-device', l).textContent === name; }), says);
          });
          check('and this Mac’s with them', lines.filter(titled).length === pr.sessions.length + there.length, lines.length + ' of ' + (pr.sessions.length + there.length));
          check('one on another machine doesn’t offer to open where it runs', away.every(function (l) { return titled(l).indexOf('double-click') < 0; }), away.map(titled).join(' / '));
        });
    })
    .then(done)
    .catch(stopped);
})();
