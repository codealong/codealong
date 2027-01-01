// Checks New session in the main window (newSession.ts, useNewSession.ts, NewSession.tsx): + opens it
// in Sessions' panel in place of the selected row's, with the cursor in its box, which is the reply
// box its session will have, where that will be, its foot saying what it starts on (changed from
// there), and over it the bots you write to and the todos ready to start. An account at the window's foot opens it on that account. What's written is
// kept: a row picked puts the panel away, and ⌘N brings it back. With a prompt who else could take it
// is over the box, ↑ going up to them, and ⏎ there sends it and shows who to. A start that fails says
// why, with what was written back in the box; one that goes shows it as the first of its
// conversation, through another view and back without a second start, until the board lists the
// session, which then takes the panel's place, selected, with the cursor in its box. A start answered
// after another New session opened leaves that one, and what's written in it, as it is.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/new-session-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'Northwind');
  localStorage.setItem('codealong.age', 'all');
  localStorage.removeItem('codealong.draft.new');

  var PROMPT = 'Tidy the login page and its errors';
  // The first start fails; the rest wait until the check answers them (`answer`).
  var starts = 0;
  var pending = null;
  var KEY = 'claude:claude2:0f5e1a2b-new-session-check';
  var board = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'route_quick') return new Promise(function () {});
    if (cmd === 'get_board') {
      return Promise.resolve(real(cmd, args, options)).then(function (b) {
        // Both bots are Northwind's, and written to.
        b.bots = (b.bots || []).map(function (x) { return Object.assign({}, x, { project: 'Northwind', wrote: { at: Date.now() - 3600e3, times: x.id === 'b-sec' ? 9 : 2 } }); });
        board = b;
        return b;
      });
    }
    if (cmd !== 'start_from_quick') return real(cmd, args, options);
    window.__calls.push([cmd, args]);
    starts += 1;
    if (starts === 1) return Promise.reject('That worktree just changed. Try again.');
    return new Promise(function (resolve) { pending = resolve; });
  };
  var answer = function (started) {
    var r = pending;
    pending = null;
    if (r) r(started);
    return wait(200);
  };
  var showView = function (v) {
    window.__emit('reveal', { kind: 'view', view: v });
    return wait(300);
  };

  var panel = newSession.panel;
  var field = function () { return q('.ca-sessinsp .ca-composer > .ca-composer-field'); };
  var box = function () { return q('.ca-newsess:not(.is-starting) .ca-composer-field textarea'); };
  var start = function () { return q('.ca-newsess .ca-composer-send:not(.ca-composer-mic)'); };
  var ready = function () { return !start().disabled; };
  var said = function () { var n = q('.ca-newsess > .ca-quick-said'); return n ? n.textContent : ''; };
  var title = function () { var t = q('.ca-sessinsp .ca-sessinsp-title'); return t ? t.textContent : null; };
  var chip = newSession.chip;
  var chipSays = function (key) { var c = chip(key); return c ? q('span', c).textContent : null; };
  var heads = function () { return all('.ca-newsess .ca-quick-glabel').map(function (h) { return h.textContent; }); };
  var over = function () { return all('.ca-newsess-list .ca-quick-row-title').map(function (t) { return t.textContent; }); };
  var row = function (words) { return all('.ca-newsess-list .ca-quick-row').filter(function (r) { return q('.ca-quick-row-title', r).textContent === words; })[0]; };
  var aside = function () { return !!q('.ca-newsess .ca-composer-footrow.is-aside'); };
  // What of a box shows where it is and how it's drawn: the panel's, a session's or New session's,
  // empty or with a line in it.
  var drawn = function () {
    var f = field();
    var at = f.getBoundingClientRect();
    var send = all('.ca-composer-buttons > *', f).pop().getBoundingClientRect();
    var agent = q('.ca-composer-buttons :is(.ca-modelmenu-chip, .ca-modelmenu-said)', f);
    var text = getComputedStyle(q('textarea', f));
    return JSON.stringify([at.left, at.top, at.right, at.bottom, send.right, send.bottom].map(Math.round).concat([text.font, text.padding, getComputedStyle(agent).font, agent.offsetHeight]));
  };
  // How far inside the box's sides, and above it, the open menu is, and how far from the window's top.
  var edges = function () {
    var menu = q('.ca-newsess .ca-picker').getBoundingClientRect();
    var at = field().getBoundingClientRect();
    return [at.top - menu.bottom, menu.left - at.left, at.right - menu.right, menu.top];
  };
  var within = function () { return edges().every(function (e) { return e >= -0.5; }); };
  var measured = function () { return JSON.stringify(edges()); };
  var write = function (text) {
    type(box(), text);
    return wait(100);
  };
  var opened = function () { return until(function () { return !!box() && document.activeElement === box(); }, 3000, 'New session with the cursor in its box'); };
  var rows = function () { return all('.ca-board [role="listbox"] [role="option"]'); };
  var enter = function (o) { key(box(), Object.assign({ key: 'Enter', code: 'Enter' }, o)); };
  // From the list: ⌘N in a session's box is left to it.
  var openByKey = function () {
    if (document.activeElement) document.activeElement.blur();
    key(document.body, { key: 'n', code: 'KeyN', metaKey: true });
    return opened();
  };

  var starting = null;
  var session = null;
  say('new session check: waiting for Sessions');
  until(function () { return rows().length > 1; }, 20000, 'Sessions lists fewer than two rows')
    .then(function () { return showView('prs'); })
    .then(function () {
      q('.ca-win-bar-group [aria-label="New session"]').click();
      return opened();
    })
    .then(function () {
      check('+ opens New session in the panel, from another view too', title() === 'New session' && !!q('.ca-newsess'), title());
      return until(function () { return !!chipSays('Repo (⌘T)') && !!chipSays('(⌘L)'); }, 5000, 'what it starts on');
    })
    .then(function () {
      check('its box says where it starts and the agent', /^northwind-/.test(chipSays('Repo (⌘T)')) && chip('Repo (⌘T)') === chip('Worktree (⌘B)') && !!chipSays('(⌘L)'), [chipSays('Repo (⌘T)'), chipSays('(⌘L)')].join(' | '));
      check('Start is off while the box is empty', !ready());
      check('over it are the bots you write to and the todos ready to start', heads().join().indexOf('Or write to') === 0 && over()[0] === 'Security obligations' && over()[1] === 'Release captain' && heads().join().indexOf('Ready todos') > 0, heads().join(' | ') + ': ' + over().join(' | '));
      var last = all('.ca-newsess-list .ca-quick-row').pop().getBoundingClientRect();
      var at = field().getBoundingClientRect();
      check('right over it, and it’s at the panel’s foot', at.top >= last.bottom && at.top - last.bottom < 24 && panel().getBoundingClientRect().bottom - at.bottom < 24, JSON.stringify([at.top - last.bottom, panel().getBoundingClientRect().bottom - at.bottom]));
      newSession.close();
      return until(function () { return !panel() && !!q('.ca-prrow'); }, 3000, 'closing it to go back to the PRs');
    })
    .then(function () {
      check('closing it goes back to the view it opened from', true);
      var account = all('.ca-uchip').filter(function (b) { return !b.closest('[aria-hidden="true"]') && q('.ca-uchip-name', b).textContent === 'codex'; })[0];
      account.click();
      return opened();
    })
    .then(function () { return until(function () { return chipSays('(⌘L)') === 'codex'; }, 3000, 'the account clicked on the agent’s chip (it says ' + chipSays('(⌘L)') + ')'); })
    .then(function () {
      check('an account at the window’s foot opens it on that account', true);
      key(box(), { key: 't', code: 'KeyT', metaKey: true });
      return until(function () { return !!q('.ca-newsess .ca-composer-field .ca-picker'); }, 2000, 'the repo menu on ⌘T');
    })
    .then(function () {
      check('its menus open up over the rows, within the box', within(), measured());
      // The agent's, the widest, in a panel as narrow as a worktree's.
      q('.ca-win-body').style.setProperty('--panel-w', '340px');
      key(document.activeElement, { key: 'Escape' });
      return wait(150);
    })
    .then(function () {
      key(box(), { key: 'l', code: 'KeyL', metaKey: true });
      return until(function () { return !!q('.ca-newsess .ca-composer-field .ca-picker.is-agents'); }, 2000, 'the agent menu on ⌘L');
    })
    .then(function () {
      check('the widest too, in a narrow panel', panel().getBoundingClientRect().width < 360 && within(), panel().getBoundingClientRect().width + ' ' + measured());
      key(document.activeElement, { key: 'Escape' });
      // Narrower still than a worktree's, where this foot is too long for one line.
      q('.ca-win-body').style.setProperty('--panel-w', '300px');
      return wait(150);
    })
    .then(function () {
      var foot = q('.ca-newsess .ca-composer-footrow');
      var agent = chip('(⌘L)').getBoundingClientRect();
      check('where the agent has a line of its own, as in a reply box, and nothing is past the box', agent.top >= chip('Repo (⌘T)').getBoundingClientRect().bottom && foot.scrollWidth <= foot.clientWidth, foot.scrollWidth + ' in ' + foot.clientWidth);
      q('.ca-win-body').style.removeProperty('--panel-w');
      return wait(150);
    })
    .then(function () {
      q('.ca-newsess .ca-quick-scope .ca-quick-project').click();
      return until(function () { return !!q('.ca-newsess .ca-composer-field > .ca-picker'); }, 2000, 'the project menu from the list’s head');
    })
    .then(function () {
      check('and the projects’', within(), measured());
      key(document.activeElement, { key: 'Escape' });
      return wait(150);
    })
    .then(function () {
      key(box(), { key: 't', code: 'KeyT', metaKey: true });
      return until(function () { return !!q('.ca-newsess .ca-composer-field .ca-picker'); }, 2000, 'the repo menu again');
    })
    .then(function () {
      var api = all('.ca-newsess .ca-picker-opt').filter(function (o) { return q('.ca-picker-title', o).textContent === 'northwind-api'; })[0];
      api.click();
      return until(function () { return chipSays('Repo (⌘T)') === 'northwind-api'; }, 2000, 'the repo picked');
    })
    .then(function () { return write(PROMPT); })
    .then(function () { return showView('prs').then(function () { return showView('sessions'); }).then(opened); })
    .then(function () {
      check('another view and back leaves it as it was', box().value === PROMPT && chipSays('Repo (⌘T)') === 'northwind-api' && chipSays('(⌘L)') === 'codex', [box().value, chipSays('Repo (⌘T)'), chipSays('(⌘L)')].join(' | '));
      check('what it says is what ⏎ starts', ready() && !aside() && start().getAttribute('aria-label') === 'Start' && /⏎ or ⌘⏎ starts it/.test(start().title), start().title);
      // Another row takes the panel's place, and what was written and picked waits for the next.
      rows()[1].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
      return until(function () { return !panel(); }, 3000, 'the panel giving way to the row picked');
    })
    .then(openByKey)
    .then(function () {
      check('a row picked puts it away, and ⌘N brings back what was written', box().value === PROMPT, box().value);
      return until(function () { return heads()[0] && heads()[0].indexOf('Or send it to') === 0; }, 3000, 'who else could take it');
    })
    .then(function () {
      check('with a prompt, who could take it instead is over the box', over()[0] === 'Security obligations' && over()[1] === 'Release captain', over().join(' | '));
      enter();
      return until(function () { return !!said(); }, 3000, 'why the start failed');
    })
    .then(function () {
      check('a start that fails says why, with what was written back in the box', /That worktree just changed/.test(said()) && !!box() && box().value === PROMPT && starts === 1, said() + ' / ' + (box() ? box().value : 'no box'));
      return opened();
    })
    .then(function () {
      enter();
      return until(function () { return starts === 2; }, 3000, 'the second start');
    })
    .then(function () {
      var spec = sent('start_from_quick')[1].spec;
      check('⏎ starts it on what the box is set to, for nobody', spec.prompt === PROMPT && !!spec.laneId && !!spec.account && !spec.from, JSON.stringify(spec));
      starting = drawn();
      check('and shows it as the first of its conversation, starting', !box() && panel().textContent.indexOf(PROMPT) >= 0 && /Starting /.test(panel().textContent), panel().textContent.slice(0, 200));
      return showView('prs').then(function () { return showView('sessions'); });
    })
    .then(function () {
      check('through another view and back, without a second start', !!panel() && /Starting /.test(panel().textContent) && starts === 2, panel() ? panel().textContent.slice(0, 120) : 'gone');
      return answer({ key: KEY, message: null });
    })
    .then(function () {
      // The board lists the session it started.
      var next = JSON.parse(JSON.stringify(board));
      var spec = sent('start_from_quick')[1].spec;
      var lane = next.lanes.filter(function (l) { return l.id === spec.laneId; })[0];
      var like = JSON.parse(JSON.stringify(next.lanes.filter(function (l) { return l.sessions.length; })[0].sessions[0]));
      lane.sessions.unshift(Object.assign(like, { key: KEY, id: KEY.split(':')[2], title: 'Tidy the login page', status: 'working', live: true, archived: false, helper: null, origin: null, bot: null, pinned: false, lastActivity: Date.now(), statusSince: Date.now() }));
      window.__emit('board', { rev: (next.rev || 0) + 1, full: Object.assign(next, { rev: (next.rev || 0) + 1 }) });
      return until(function () { return !panel() && title() === 'Tidy the login page'; }, 5000, 'the session in the panel’s place (it shows ' + title() + ')');
    })
    .then(function () { return until(function () { return document.activeElement && !!document.activeElement.closest('.ca-sessinsp .ca-composer'); }, 3000, 'the cursor in its box'); })
    .then(function () {
      check('the session takes its place once the board lists it, with the cursor in its box', true);
      session = drawn();
      return openByKey();
    })
    .then(function () {
      check('New session’s box is a session’s, in its place, and stays put as it starts', drawn() === session && starting === session, [drawn(), starting, session].join(' | '));
      check('and the next one opens empty', box().value === '', box().value);
      return write(PROMPT);
    })
    .then(function () { return until(function () { return heads()[0] && heads()[0].indexOf('Or send it to') === 0; }, 3000, 'who else could take it'); })
    .then(function () {
      // Up past who else there is to the first of them.
      var ups = over().length;
      var step = function (n) { if (n === 0) return Promise.resolve(); key(box(), { key: 'ArrowUp', code: 'ArrowUp' }); return wait(40).then(function () { return step(n - 1); }); };
      key(box(), { key: 'ArrowUp', code: 'ArrowUp' });
      return wait(60).then(function () {
        var lit = q('.ca-newsess-list .ca-quick-row.is-active');
        check('↑ goes to the row over the box, and the box’s settings stand back', !!lit && lit === all('.ca-newsess-list .ca-quick-row').pop() && aside(), lit ? lit.textContent : 'none');
        return step(ups - 1);
      });
    })
    .then(function () {
      check('and on up to the first', q('.ca-newsess-list .ca-quick-row.is-active') === row('Security obligations'), (q('.ca-newsess-list .ca-quick-row.is-active') || { textContent: 'none' }).textContent);
      enter();
      return until(function () { return sent('send_to_bot').length === 1; }, 3000, 'the send to the bot');
    })
    .then(function () {
      var to = sent('send_to_bot')[0];
      check('⏎ there sends it to that bot and shows it', to.id === 'b-sec' && to.text === PROMPT && !panel(), JSON.stringify(to));
      return openByKey();
    })
    .then(function () {
      check('with nothing left in the box', box().value === '', box().value);
      return wait(700);
    })
    .then(function () {
      // That bot is the row selected now, under New session.
      row('Security obligations').click();
      return until(function () { return !panel(); }, 3000, 'New session giving way to the bot it’s over');
    })
    .then(function () {
      check('with nothing typed a bot is shown, the one selected too', title() === 'Security obligations', title());
      return openByKey();
    })
    .then(function () {
      var at = all('.ca-sessionlist [role="option"][aria-selected="true"], .ca-board [role="listbox"] [role="option"][aria-selected="true"]')[0];
      at.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
      return until(function () { return !panel(); }, 3000, 'New session giving way to the row it’s over');
    })
    .then(function () {
      check('and a click on the row it’s over goes back to that', true);
      return openByKey();
    })
    .then(function () {
      // A click does a row once it has sat still a moment (aim.ts `SEEN_MS`).
      return wait(700);
    })
    .then(function () {
      row('Rotate the API keys').click();
      return until(function () { return !!box() && box().value.indexOf('Rotate the API keys') === 0; }, 3000, 'the todo’s prompt');
    })
    .then(opened)
    .then(function () {
      check('a todo ready to start gets the box ready for it', /For “Rotate the API keys”/.test(q('.ca-newsess .ca-quick-todo').textContent), q('.ca-newsess .ca-quick-todo').textContent);
      newSession.close();
      return until(function () { return !panel(); }, 3000, 'the panel closed');
    })
    .then(openByKey)
    .then(function () {
      check('put away, its prompt isn’t left in the next one’s box', box().value === '', box().value);
      return write('One start');
    })
    .then(function () {
      enter();
      return until(function () { return starts === 3; }, 3000, 'the third start');
    })
    .then(openByKey)
    .then(function () { return write('Another, half written'); })
    .then(function () { return answer({ key: KEY + '-late', message: null }); })
    .then(function () {
      check('a start answered after another opened leaves that one as it is', !!box() && box().value === 'Another, half written', box() ? box().value : 'gone');
    })
    .then(function () {
      // The quick panel's Start with nothing typed: its box's settings come along.
      var lane = board.lanes.filter(function (l) { return l.repo === 'northwind-api' && !l.device; })[0];
      window.__emit('reveal', { kind: 'new', ask: { project: 'Northwind', laneId: lane.id, agent: 'codex|', effort: null, place: 'codealong', newWorktree: false, todos: [] } });
      return until(function () { return !!panel() && chipSays('(⌘L)') === 'codex' && chipSays('Repo (⌘T)') === 'northwind-api' + (lane.origin === 'main' ? '' : ' / ' + lane.callsign); }, 3000, 'New session as the quick panel’s box was set');
    })
    .then(function () {
      check('the quick panel’s Start opens it as its box was set', true);
    })
    .then(done, stopped);
})();
