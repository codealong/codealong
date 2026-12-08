// Checks the switch that has a PR's primary session told of what happens on it (PrLink.tsx,
// nudges.rs), on the card of a session's PR chip, and the setting that turns it on for every PR of
// yours (Settings › Automation, `[pull_requests] nudge_by_default`). The first session a PR lists has
// that PR made an open one with the nudge off, that session its primary, and another session listed
// on it too: hovering its chip in the session's header shows the card with the primary session
// first, tagged with why it's the one, and the switch off, naming it; a click turns it on for that PR alone (set_pr_nudge
// with its key) and the card says so at once; a board that says the same keeps it on, and one that
// says it's on by the setting says that; with its primary session stopped, it says what the board
// says becomes of the news (`prStopped`): resumed for what asks for work, not beside another of the
// PR's sessions that runs, or nothing; one marked done this week, taken out of the archive for it,
// with nothing to watch it by. A box under the words watches it (set_pr_watch), and the
// words say everything while it does, whatever nudges are kept to. A second click turns
// the nudge off, a watch the board hasn't said yet with it. A merged PR's card
// has no switch. Then the setting, off by default, saves `[pull_requests]` as config.toml has it;
// what a nudge tells of, a merge apart under Everything and its own box under the others;
// asking for a re-review once fixes are pushed, off by default, saves `[pull_requests]` too, as
// putting reviews before the sessions that need you does; and resuming a stopped primary, on by
// default, saves `[sessions]`.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/pr-nudge-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var picked = null;
  var other = null;
  var board = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    // Settings as a config.toml without [pull_requests] has them, whatever this Mac's says.
    if (cmd === 'get_config') {
      return p.then(function (view) {
        var config = Object.assign({}, view.config);
        delete config.pull_requests;
        return Object.assign({}, view, { config: config });
      });
    }
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      b.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (picked || s.visitor || s.archived || l.hidden || l.device) return;
          s.flagged = false;
          var pr = b.prs.find(function (x) { return x.sessions.some(function (y) { return y.key === s.key; }); });
          if (pr) picked = { key: s.key, lane: l.id, title: s.title, pr: pr };
        });
      });
      if (picked) {
        // Another session listed on it, the most recent that isn't the primary, so the primary
        // coming first is the card's doing.
        b.lanes.forEach(function (l) {
          l.sessions.forEach(function (s) {
            if (s.key === picked.key || s.visitor || s.archived || l.hidden || l.device) return;
            if (!other || s.lastActivity > other.lastActivity) other = { key: s.key, lane: l.id, lastActivity: s.lastActivity };
          });
        });
        b.prs.forEach(function (x) {
          if (x.key !== picked.pr.key) return;
          Object.assign(x, { state: 'open', mergedAt: null, closedAt: null, nudge: false, nudgeByDefault: false, primary: picked.key, primaryBy: 'picked' });
          if (other && !x.sessions.some(function (y) { return y.key === other.key; })) x.sessions.push({ key: other.key, lane: other.lane });
        });
        // The session's header shows its worktree's PR and the PRs that list it: this one either way.
        b.lanes.forEach(function (l) {
          if (l.id === picked.lane && l.pr && l.pr.number === picked.pr.number) Object.assign(l.pr, { state: 'open', mergedAt: null, closedAt: null });
        });
      }
      // What a nudge tells of as a config.toml without [pull_requests] has it, as Settings does:
      // the board's is this Mac's, which the card says.
      b.nudgeAbout = 'everything';
      Object.keys(b.repos || {}).forEach(function (k) { delete b.repos[k].pull_requests; });
      (b.teamFiles || []).forEach(function (t) { if (t.settings) t.settings.nudgeAbout = null; });
      // The check's own copy to change and push: the page keeps the parts of a push that equal
      // what it has, so changing the board it holds would look like no change at all. Taken from
      // the first board read: the stub reads it again for the card's merge box, which would undo
      // what the check has pushed since.
      if (!board) board = JSON.parse(JSON.stringify(b));
      return b;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var title = function () { var t = document.querySelector('.ca-sessinsp .ca-sessinsp-title'); return t ? t.textContent : null; };
  var chip = function () {
    return Array.prototype.filter.call(document.querySelectorAll('.ca-sessinsp .ca-prchipcard'), function (c) { return new RegExp('#' + picked.pr.number + '(\\D|$)').test(c.textContent); })[0];
  };
  var card = function () { return document.querySelector('.ca-prhover'); };
  var toggle = function () { return card() && card().querySelector('.ca-prhover-nudge'); };
  var on = function () { return toggle().getAttribute('aria-checked') === 'true'; };
  var says = function () { return toggle().parentNode.querySelector('.ca-hovercard-meta').textContent; };
  var hover = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var leave = function (el) { el.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body })); };
  var push = function (change) {
    board.prs.forEach(function (x) { if (x.key === picked.pr.key) Object.assign(x, change); });
    board.generatedAt = Date.now();
    window.__emit('board', JSON.parse(JSON.stringify(board)));
  };
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var box = function (words) { return all('.ca-settings-check').filter(function (l) { return words.test(l.textContent); })[0]; };

  (async function () {
    try {
      say('pr nudge check: waiting for the list');
      await until(function () { return row(); }, 20000).catch(function () { throw new Error('no session on the board that a PR lists'); });
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      await until(function () { return title() === picked.title && chip(); }, 10000, "the clicked session's panel, with its PR's chip");
      hover(chip());
      await until(toggle, 3000, "the card of the session's PR chip, with its switch");

      check('the card names the PR', card().querySelector('.ca-prhover-ref').textContent === picked.pr.repoSlug + '#' + picked.pr.number);
      var rows = all('.ca-psess', card());
      if (other) {
        check('its primary session comes first, tagged', rows.length >= 2 && rows[0].querySelector('.ca-psess-title').textContent === picked.title && !!rows[0].querySelector('.ca-psess-primary') && !rows[1].querySelector('.ca-psess-primary'), rows.map(function (r) { return r.textContent; }).join(' | '));
        var tag = rows.length > 0 && rows[0].querySelector('.ca-psess-primary');
        check('its Primary tag says why it is the one', !!tag && /^The PR’s primary session: .* It was picked as the primary one\. The PR’s menu picks another/.test(tag.title), tag ? tag.title : 'no tag');
        check('the switch says only the primary is nudged', /^Nudge its primary session on updates/.test(toggle().textContent), toggle().textContent);
      } else {
        note('no second session to list on the PR');
      }
      var named = '“' + picked.title + '”';
      check('its nudge is off, as every PR starts, and says who turning it on tells', !on() && says() === 'Off for this PR. Turned on, ' + named + ' is told of reviews, comments, an approval, a merge, failing checks and conflicts.', says());
      check('nothing is sent until it is clicked', calls('set_pr_nudge').length === 0);
      var r = card().getBoundingClientRect();
      check('the card is inside the window', r.left >= 0 && r.top >= 0 && r.right <= window.innerWidth && r.bottom <= window.innerHeight, [r.left, r.top, r.right, r.bottom].map(Math.round).join(','));
      toggle().click();
      await wait(100);

      var sent = calls('set_pr_nudge');
      var a = sent.length && sent[sent.length - 1][1];
      check('a click turns it on for that PR', sent.length === 1 && a.key === picked.pr.key && a.on === true, JSON.stringify(a));
      var onWords = new RegExp('^On for this PR\\. ' + named.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ', its primary session, (is sent a message|isn’t running here)');
      check('and the card stays up and says so at once, naming the session told', !!toggle() && on() && onWords.test(says()), toggle() && says());
      push({ nudge: true });
      await wait(200);
      check('the board that says so keeps it on', !!toggle() && on());
      push({ state: 'approved' });
      await wait(200);
      check('approved, it still says so', onWords.test(says()), says());
      push({ nudgeByDefault: true });
      await wait(200);
      check('on by the setting, it says that', /^On for every PR of yours, by Settings\. /.test(says()), says());
      // Its primary stopped: what becomes of the news, as the engine works it out for the board
      // (nudges.rs `stopped_primaries`).
      var running = function (live) {
        board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === picked.key) s.live = live; }); });
      };
      var stopped = function (what) {
        board.prStopped = {};
        if (what) board.prStopped[picked.pr.key] = what;
        push({});
      };
      running(false);
      stopped('resumes');
      await wait(200);
      check('its primary stopped, it says it’s resumed for what asks for work', /isn’t running here, so it’s resumed out of sight to be told when someone else asks for changes or comments and when its checks fail or its branch conflicts with its base, never for an approval or a merge\.$/.test(says()), says());
      stopped('beside');
      await wait(200);
      check('with another of its sessions running, it says it isn’t resumed beside it', /isn’t running here, and another of the PR’s sessions is, so it isn’t resumed beside that one: nobody is told until it runs\.$/.test(says()), says());
      stopped('never');
      await wait(200);
      check('when it can’t be, nobody is told until it runs', /isn’t running here, so nobody is told until it is\.$/.test(says()), says());
      // A primary you marked done this week, which the board doesn't list: it's taken out of the
      // archive for what asks for work, and there's no box to watch it with, since a watch is the
      // pick of a session the board lists (board/prs.rs `done_primaries`).
      push({ primary: picked.key + '-done', primaryBy: 'pushed' });
      stopped('resumes');
      await wait(200);
      check('a primary marked done this week is taken out of the archive, with no box to watch it', /Its primary session, which you marked done this week, is taken out of the archive and resumed out of sight to be told when someone else asks for changes or comments/.test(says()) && !card().querySelector('.ca-prhover-watch'), says());
      push({ primary: picked.key, primaryBy: 'picked' });
      var flag = function (value) {
        board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === picked.key) s.flagged = value; }); });
      };
      flag(true);
      board.sessions = Object.assign({}, board.sessions, { block_flagged_sessions: true });
      stopped('resumes');
      await wait(200);
      check('a flagged primary is blocked even when it could be resumed', /was flagged by its provider. PR notifications are blocked in Settings › Automation\.$/.test(says()) && !/resumed out of sight/.test(says()), says());
      running(true);
      stopped(null);
      await wait(200);
      check('a running flagged primary is blocked too', /PR notifications are blocked/.test(says()), says());
      board.sessions.block_flagged_sessions = false;
      push({});
      await wait(200);
      check('changing only the protection setting updates the open card', /is sent a message/.test(says()) && !/blocked/.test(says()), says());
      flag(false);
      push({});
      await wait(200);
      // Watching it: a box under Everything too, where it still wakes a session that stopped.
      var watchBox = function () { return card().querySelector('.ca-prhover-watch input'); };
      check('with nudges telling everything, there is still a box to watch it, unticked', !!watchBox() && !watchBox().checked);
      board.nudgeAbout = 'feedback-and-checks';
      push({});
      await wait(200);
      check('kept to less, a box to watch it, unticked, under words that leave an approval out', !!watchBox() && !watchBox().checked && /never for an approval or a merge\.$/.test(says()), says());
      watchBox().click();
      await wait(100);
      var watching = calls('set_pr_watch');
      check('ticked, it watches that PR, and the card says everything at once', watching.length === 1 && watching[0][1].key === picked.pr.key && watching[0][1].on === true && watchBox().checked && /when it’s approved, merged or closed/.test(says()), says());
      push({ watched: true });
      await wait(200);
      check('the board that says so keeps it ticked', watchBox().checked && /when it’s approved, merged or closed/.test(says()), says());
      running(false);
      stopped('resumes');
      await wait(200);
      check('watched, a primary that stopped is resumed for all of it', /resumed out of sight to be told when someone else reviews it, asks for changes or comments, when it’s approved, merged or closed/.test(says()), says());
      running(true);
      stopped(null);
      await wait(200);
      watchBox().click();
      await wait(100);
      watching = calls('set_pr_watch');
      check('unticked, it stops watching, the nudge left on', watching.length === 2 && watching[1][1].on === false && on() && /never for an approval or a merge\.$/.test(says()), says());
      push({ watched: false });
      await wait(200);
      // Ticked, then the nudge turned off before the board says either: the store has no watch, so
      // none comes back with the nudge.
      watchBox().click();
      await wait(100);
      toggle().click();
      await wait(100);
      push({ nudge: false, nudgeByDefault: false, watched: false });
      await wait(200);
      toggle().click();
      await wait(100);
      push({ nudge: true });
      await wait(200);
      check('a watch not yet on the board goes with the nudge', !watchBox().checked && /never for an approval or a merge\.$/.test(says()), says());
      board.nudgeAbout = 'everything';
      push({});
      await wait(200);
      var nudgesSent = calls('set_pr_nudge').length;
      toggle().click();
      await wait(100);

      sent = calls('set_pr_nudge');
      a = sent[sent.length - 1][1];
      check('a click on the switch turns it off for that PR', sent.length === nudgesSent + 1 && a.key === picked.pr.key && a.on === false && !on(), JSON.stringify(a));
      push({ nudge: false, nudgeByDefault: false, state: 'merged', mergedAt: Date.now(), closedAt: Date.now() });
      await wait(200);
      check('a merged PR has no switch', !card() || !toggle());
      if (card()) leave(card());

      q('.ca-side-config').click();
      await until(function () { return !!nav('Automation'); }, 3000, 'no Automation in Settings');
      nav('Automation').click();
      var setting = /Nudge a pull request’s primary session/;
      await until(function () { return !!box(setting); }, 5000, 'no nudge setting in Settings › Automation');
      var input = box(setting).querySelector('input');
      check('Settings › Automation has the setting, off by default', !input.checked, String(input.checked));
      input.click();
      await until(function () { return calls('save_config').length > 0; }, 3000, 'turning it on saved nothing');
      var cfg = calls('save_config')[0][1].config;
      check('turned on, it saves [pull_requests] as config.toml has it', cfg && cfg.pull_requests && cfg.pull_requests.nudge_by_default === true, JSON.stringify(cfg && cfg.pull_requests));
      // What a nudge tells of: everything by default, else only feedback, with checks or without.
      var aboutField = function () { return all('.ca-field').filter(function (f) { return ((q('span', f) || {}).textContent || '') === 'What a nudge tells it about'; })[0]; };
      await until(function () { return !!aboutField(); }, 3000, 'no choice of what a nudge tells of');
      var abouts = all('option', aboutField()).map(function (o) { return o.textContent; });
      check('a nudge tells of everything by default, else only comments and requests for changes, with failing checks and conflicts or without', abouts.join(' | ') === 'Everything that happens on it | Only comments and requests for changes | Comments, requests for changes, checks and conflicts' && q('select', aboutField()).value === 'everything', abouts.join(' | ') + ' / ' + q('select', aboutField()).value);
      var merges = /^Also when it’s merged/;
      var mergesInput = function () { return box(merges).querySelector('input'); };
      check('under everything, a merge is told already: its box is ticked and can’t be unticked', !!box(merges) && mergesInput().checked && mergesInput().disabled, box(merges) ? mergesInput().checked + ' ' + mergesInput().disabled : 'no box');
      var aboutSaves = calls('save_config').length;
      var aboutSelect = q('select', aboutField());
      aboutSelect.value = 'feedback';
      aboutSelect.dispatchEvent(new Event('change', { bubbles: true }));
      await until(function () { return calls('save_config').length > aboutSaves; }, 3000, 'picking what a nudge tells of saved nothing');
      var prsCfg = calls('save_config')[calls('save_config').length - 1][1].config.pull_requests;
      check('picked, it saves [pull_requests] nudge_about beside nudging by default, and says what it does', prsCfg.nudge_about === 'feedback' && prsCfg.nudge_by_default === true && /^Only when someone else comments on it, asks for changes/.test(q('small', aboutField()).textContent), JSON.stringify(prsCfg) + ' / ' + q('small', aboutField()).textContent);
      await until(function () { return !mergesInput().disabled; }, 3000, 'the merge box stayed disabled with feedback picked');
      check('feedback picked from everything starts without a merge', !mergesInput().checked, String(mergesInput().checked));
      var mergeSaves = calls('save_config').length;
      mergesInput().click();
      await until(function () { return calls('save_config').length > mergeSaves; }, 3000, 'ticking the merge box saved nothing');
      prsCfg = calls('save_config')[calls('save_config').length - 1][1].config.pull_requests;
      check('ticked, it saves feedback with merges, and the choice above stays feedback', prsCfg.nudge_about === 'feedback-and-merges' && q('select', aboutField()).value === 'feedback', JSON.stringify(prsCfg) + ' / ' + q('select', aboutField()).value);
      mergeSaves = calls('save_config').length;
      aboutSelect.value = 'feedback-and-checks';
      aboutSelect.dispatchEvent(new Event('change', { bubbles: true }));
      await until(function () { return calls('save_config').length > mergeSaves; }, 3000, 'picking checks too saved nothing');
      prsCfg = calls('save_config')[calls('save_config').length - 1][1].config.pull_requests;
      check('checks picked then, the merge goes along', prsCfg.nudge_about === 'feedback-checks-and-merges' && mergesInput().checked, JSON.stringify(prsCfg));
      // Asking a reviewer to look again once the fixes are pushed: off until turned on, as it acts as you.
      var rerequest = /Ask for a re-review once fixes are pushed/;
      await until(function () { return !!box(rerequest); }, 3000, 'no setting for asking for a re-review once fixes are pushed');
      var rerequestInput = box(rerequest).querySelector('input');
      check('Settings › Automation has asking for a re-review after fixes, off by default', !rerequestInput.checked, String(rerequestInput.checked));
      var rerequestSaves = calls('save_config').length;
      rerequestInput.click();
      await until(function () { return calls('save_config').length > rerequestSaves; }, 3000, 'turning it on saved nothing');
      prsCfg = calls('save_config')[calls('save_config').length - 1][1].config.pull_requests;
      check('turned on, it saves [pull_requests] rerequest_after_fixes beside the nudge', prsCfg.rerequest_after_fixes === true && prsCfg.nudge_by_default === true && prsCfg.nudge_about === 'feedback-checks-and-merges', JSON.stringify(prsCfg));
      // Reviews before the sessions that need you: off until turned on, the order the queue has always had.
      var first = /Put reviews before sessions that need you/;
      await until(function () { return !!box(first); }, 3000, 'no setting for putting reviews before sessions that need you');
      var firstInput = box(first).querySelector('input');
      check('Settings › Automation has putting reviews first, off by default', !firstInput.checked, String(firstInput.checked));
      var firstSaves = calls('save_config').length;
      firstInput.click();
      await until(function () { return calls('save_config').length > firstSaves; }, 3000, 'turning it on saved nothing');
      prsCfg = calls('save_config')[calls('save_config').length - 1][1].config.pull_requests;
      check('turned on, it saves [pull_requests] reviews_first beside the rest', prsCfg.reviews_first === true && prsCfg.rerequest_after_fixes === true, JSON.stringify(prsCfg));
      // Resuming a primary that stopped: on unless turned off, saved under [sessions].
      var resume = /Resume a stopped session for its pull request’s news/;
      await until(function () { return !!box(resume); }, 3000, 'no setting for resuming a stopped session for its pull request’s news');
      var resumeInput = box(resume).querySelector('input');
      check('Settings › Automation has resuming a stopped primary, on by default', resumeInput.checked, String(resumeInput.checked));
      var resumeSaves = calls('save_config').length;
      resumeInput.click();
      await until(function () { return calls('save_config').length > resumeSaves; }, 3000, 'turning it off saved nothing');
      var sessionsCfg = calls('save_config')[calls('save_config').length - 1][1].config.sessions;
      check('turned off, it saves [sessions] resume_for_pr_news', sessionsCfg && sessionsCfg.resume_for_pr_news === false, JSON.stringify(sessionsCfg));
    } catch (e) {
      return stopped(e);
    }
    done();
  })();
})();
