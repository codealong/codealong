// Checks the Schedules view (ui/SchedulesView.tsx, ui/SchedulePanel.tsx, ui/ScheduleDialog.tsx):
// a row for each of the project's schedules saying when it runs, what it does and when next, a
// paused one saying so, listed apart under Paused, and none for a chat of its own; the panel of the
// one selected, when it runs on its header's first line with the switch that turns it on and off
// at its end, and when next on the strip over it, with its runs (ScheduleRuns.tsx): a tick for
// each, the latest few a line each with the rest a click away, a line opening to all it said; the
// row's menu (menus.ts `scheduleMenu`), whose Run now and Pause send their change; and
// the dialog, which previews a time as it's written and saves what it was given, and whose
// session field (FieldPicker.tsx) finds a session by typing, says how long since it did anything,
// and brings its worktree. In a schedule's panel, as a PR's or a todo's has theirs, its latest
// run's session and the ones it started, an earlier run's a click away (boardLists.ts
// `scheduleSessions`), and no session set in under its row; one picked there shows its own panel,
// with the way back to the schedule's.
// One your machines share says which of them runs it next and where each run went, and its
// dialog keeps which machines run it, and changes it.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEDULES=scripts/preview/schedules-sample.json scripts/preview.sh schedules '' scripts/preview/schedules-check.js
(function () {
  // What a schedule does: a two-line row's, which one line leaves to the panel.
  localStorage.setItem('codealong.scheduleRows', 'two');
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-schedrow')); };
  var named = function (name) { return rows().filter(function (r) { return r.querySelector('.ca-schedrow-name').textContent === name; })[0]; };
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  };
  var type = function (input, value) {
    var set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), 'value').set;
    set.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  var bare = function (l) { return l.replace(/ ✓$/, ''); };

  // The sessions the panel lists, a line each, and its button to the rest (PanelSession.tsx).
  var lines = function () { return all('.ca-schedinsp .ca-psline .ca-sessinsp-kin'); };
  var fold = function () { return q('.ca-schedinsp .ca-sessinsp-kids-more'); };
  var shownCount = 0;
  var moreCount = 0;

  say('schedules check: waiting for the schedules');
  until(function () { return rows().length >= 5; }, 20000, 'the sample schedules')
    .then(function () {
      check('no session is set in under a schedule’s row', !q('.ca-schedlist .ca-lane.is-nested'), all('.ca-schedlist .ca-lane.is-nested').map(function (el) { return el.textContent; }).join(' | '));
      press(named('Morning triage'));
      return until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Morning triage' && lines().length > 0; }, 3000, 'its panel, with its sessions');
    })
    .then(function () {
      // The board is this Mac's: its sessions may have started others of their own, so the counts
      // go by what the button says.
      shownCount = lines().length;
      check('its panel names its latest run’s session and the two it started at least', shownCount >= 3, lines().map(function (el) { return el.textContent; }).join(' | '));
      check('what the run’s session started hangs from it', all('.ca-schedinsp .ca-psline .ca-sessinsp-elbow').length >= 2, String(all('.ca-schedinsp .ca-psline .ca-sessinsp-elbow').length));
      var more = fold() && /Show (\d+) finished/.exec(fold().textContent);
      moreCount = more ? Number(more[1]) : 0;
      check('an earlier run’s, done with, a click away', moreCount >= 1, fold() ? fold().textContent : 'none');
      fold().click();
      return until(function () { return lines().length === shownCount + moreCount; }, 3000, 'every session listed');
    })
    .then(function () {
      check('and back to the latest and those at work', fold().textContent === 'Hide finished', fold().textContent);
      fold().click();
      return until(function () { return lines().length === shownCount; }, 3000, 'the fold');
    })
    .then(function () {
      lines()[1].click();
      return until(function () { return !!q('.ca-panelback'); }, 3000, 'the session’s own panel');
    })
    .then(function () {
      var back = q('.ca-panelback');
      check('a session picked there shows its own panel, the way back naming the schedule', back.textContent.indexOf('Morning triage') >= 0 && !q('.ca-schedinsp'), back.textContent);
      check('and its schedule’s row isn’t the one selected meanwhile', !named('Morning triage').classList.contains('is-selected'), named('Morning triage').className);
      // The window's keys go by it, as by a session selected in a list: ⌘N starts in its worktree.
      q('.ca-schedlist').focus();
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', code: 'KeyN', metaKey: true, bubbles: true, cancelable: true }));
      return until(function () { return !!newSession.chip('Worktree (⌘B)'); }, 3000, 'New session in its worktree');
    })
    .then(function () {
      check('⌘N starts a session in its worktree', true);
      newSession.close();
      return until(function () { return !!q('.ca-panelback'); }, 3000, 'the schedule’s session again');
    })
    .then(function () {
      q('.ca-panelback').click();
      return until(function () { return !!q('.ca-schedinsp'); }, 3000, 'the schedule’s panel again');
    })
    .then(function () {
      var triage = named('Morning triage');
      check('a row says when it runs', triage.textContent.indexOf('Weekdays at 9:00') >= 0, triage.textContent);
      check('and what it does', !!triage.querySelector('.ca-schedrow-does') && triage.querySelector('.ca-schedrow-does').textContent.indexOf('New session in') === 0, triage.textContent);
      check('and when it runs next', /Next in/.test(triage.querySelector('.ca-schedrow-next').textContent), triage.textContent);
      var paused = named('Weekly dependency check');
      check('a paused one says so', paused.classList.contains('is-paused') && paused.querySelector('.ca-schedrow-next').textContent === 'Paused', paused.textContent);
      var apart = paused.closest('.ca-bayblock');
      var head = apart && apart.querySelector('.ca-bay--section');
      check('and is listed apart under Paused, counted', !!head && /^Paused\s*1/.test(head.textContent) && apart.querySelectorAll('.ca-schedrow').length === 1, head ? head.textContent : 'not under a heading');
      var failed = named('Release notes');
      check('one whose last run failed says so', failed.textContent.indexOf('Last run failed') >= 0, failed.textContent);
      var blind = q('.ca-schedrow-problem', named('Once the atlas deploy is out'));
      check('one whose watch’s last look failed says so, with why', !!blind && blind.textContent === 'Last look failed' && /gh auth login/.test(blind.title), blind ? blind.outerHTML : 'no mark');
      check('and one whose last look worked has no mark', !q('.ca-schedrow-problem', named('After each deploy')), named('After each deploy').textContent);
      check('a chat of its own is in no project, so only All projects lists it', !named('Standup notes'), rows().map(function (r) { return r.querySelector('.ca-schedrow-name').textContent; }).join(' | '));
      // Not the paused one, nor the finished one.
      var running = rows().filter(function (r) { return !r.classList.contains('is-harness') && !r.classList.contains('is-paused'); }).length;
      check('the sidebar counts the ones that run', running > 0 && new RegExp('Schedules\\s*' + running + '\\b').test(q('.ca-side').textContent.replace(/\s+/g, ' ')), running + ' running; ' + q('.ca-side').textContent);
      press(named('After each deploy'));
      return until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'After each deploy'; }, 3000, 'its panel');
    })
    .then(function () {
      var panel = q('.ca-schedinsp');
      check('its panel says what it watches', !!panel.querySelector('.ca-schedinsp-code') && panel.textContent.indexOf('Last look') >= 0, panel.textContent);
      var when = panel.querySelector('.ca-insp-title .ca-schedinsp-when');
      var strip = panel.querySelector(':scope > .ca-reply-queue .ca-reply-queue-note');
      check('its header says when it looks', !!when && /^When `/.test(when.textContent), when ? when.textContent : 'no when in its header');
      check('and the strip over it when next', !!strip && /^(Next look in |Looks now)/.test(strip.textContent), strip ? strip.textContent : 'no words on its strip');
      check('and its runs', panel.querySelectorAll('.ca-schedlog-run').length === 2, panel.textContent);
      check('and that it keeps one session going', panel.textContent.indexOf('Keeps one session going') >= 0, panel.textContent);
      // What it says can be selected, to copy; what's pressed can't. An element's own `auto` is
      // what's around it.
      var selectable = function (el) {
        for (var e = el; e; e = e.parentElement) {
          var v = getComputedStyle(e).userSelect || getComputedStyle(e).webkitUserSelect;
          if (v && v !== 'auto') return v !== 'none';
        }
        return true;
      };
      var said = ['.ca-schedinsp-when', '.ca-schedinsp-name', '.ca-schedinsp-code', '.ca-schedinsp-check', '.ca-schedinsp-settings li', '.ca-schedinsp-prompt'];
      var fixed = said.filter(function (s) { var el = panel.querySelector(s); return !el || !selectable(el); });
      check('what its panel says can be selected', fixed.length === 0, 'not: ' + fixed.join(', '));
      var pressed = ['.ca-schedinsp-switch', '.ca-label', '.ca-schedlog-line', ':scope > .ca-reply-queue .ca-hotkey'].filter(function (s) { var el = panel.querySelector(s); return !el || selectable(el); });
      check('its switch, labels and buttons can’t be', pressed.length === 0, 'can: ' + pressed.join(', '));
      // Whether it runs is a switch after its name, not one of the head's buttons.
      var on = panel.querySelector('.ca-panelhead-name [role="switch"]');
      var strip = all(':scope > .ca-reply-queue .ca-hotkey', panel).map(function (b) { return b.textContent; });
      check('a switch after its name says it’s on', !!on && on.getAttribute('aria-checked') === 'true' && on.textContent === 'Active' && !!on.querySelector('.ca-switch.is-lg.is-on'), on ? on.outerHTML.slice(0, 200) : 'no switch');
      check('and the strip has no Pause beside it', strip.indexOf('Pause') < 0 && strip.indexOf('Resume') < 0, strip.join(' | '));
      var n = sent('schedule_op').length;
      on.click();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'the switch');
    })
    .then(function () {
      var op = last('schedule_op').op;
      check('turning it off pauses it', op.op === 'pause' && op.paused === true && op.id === 's-1', JSON.stringify(op));
      return menuOf(named('After each deploy'));
    })
    .then(function (labels) {
      note('menu: ' + labels.join(' | '));
      check('its menu runs, changes, pauses and deletes it', ['Run now', 'Edit…', 'Pause', 'Delete schedule'].every(function (l) { return labels.map(bare).indexOf(l) >= 0; }), labels.join(' | '));
      var n = sent('schedule_op').length;
      menuItem('Run now')();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'Run now');
    })
    .then(function () {
      var op = last('schedule_op').op;
      check('Run now asks for a run', op.op === 'run' && op.id === 's-1', JSON.stringify(op));
      return menuOf(named('After each deploy'));
    })
    .then(function () {
      var n = sent('schedule_op').length;
      menuItem('Pause')();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'Pause');
    })
    .then(function () {
      var op = last('schedule_op').op;
      check('Pause pauses it', op.op === 'pause' && op.paused === true, JSON.stringify(op));
      press(named('Morning triage'));
      return until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Morning triage'; }, 3000, 'its panel');
    })
    .then(function () {
      var panel = q('.ca-schedinsp');
      check('one your machines share says which runs it next', /Runs onOne of your machines each time · Next on Mac mini/.test(panel.textContent), panel.textContent);
      var when = panel.querySelector('.ca-insp-title .ca-schedinsp-when');
      var labels = all('.ca-schedinsp .ca-label').map(function (el) { return el.textContent; });
      var strip = panel.querySelector(':scope > .ca-reply-queue .ca-reply-queue-note');
      check('a timed one says when in its header, with no When section to say it again', !!when && when.textContent === 'Weekdays at 9:00' && labels.indexOf('When') < 0, (when ? when.textContent : 'no when in its header') + ' | ' + labels.join(', '));
      check('and the strip over it when next', !!strip && /^Next run (in |\w{3} )/.test(strip.textContent), strip ? strip.textContent : 'no words on its strip');
      var ran = all('.ca-schedlog-on').map(function (el) { return el.textContent; });
      check('and where a run went when it was another machine', ran.length === 1 && ran[0] === 'on Mac mini', ran.join(' | '));
      // Its eight runs: a tick each, the oldest first, and the latest six a line each.
      var ticks = all('.ca-schedticks .ca-schedtick', panel);
      check('a tick for each run, the oldest first, each as it went', ticks.length === 8 && ticks[ticks.length - 1].classList.contains('is-done') && ticks[3].classList.contains('is-failed') && ticks[5].classList.contains('is-none'), ticks.map(function (t) { return t.className; }).join(' | '));
      var lines = all('.ca-schedlog-run', panel);
      check('the latest six listed, a line each, the newest first', lines.length === 6 && lines[0].querySelector('.ca-schedlog-day').textContent !== '' && /^Started\s*On claude, opus$/.test(lines[0].querySelector('.ca-schedlog-what').textContent), lines.map(function (l) { return l.textContent; }).join(' | '));
      check('a late one says so, with no time where its line says when', /^Started\s*late\s*On codex$/.test(lines[1].querySelector('.ca-schedlog-what').textContent), lines[1].textContent);
      check('one run by hand says why, and its session is a click away', /^Started\s*Run now$/.test(lines[3].querySelector('.ca-schedlog-what').textContent) && !!lines[3].querySelector('button.ca-schedlog-session'), lines[3].textContent);
      var more = q('.ca-schedlog-all', panel);
      check('the rest a click away', !!more && more.textContent === 'Show 2 earlier runs', more ? more.textContent : 'no button');
      more.click();
      return until(function () { return all('.ca-schedlog-run', q('.ca-schedinsp')).length === 8; }, 3000, 'every run listed');
    })
    .then(function () {
      var failed = q('.ca-schedinsp .ca-schedlog-run.is-failed');
      var line = failed.querySelector('.ca-schedlog-line');
      check('a failed one says why on its line', failed.querySelector('.ca-schedlog-why').textContent === 'It couldn’t start: claude is at its limit until 11:00.' && line.getAttribute('aria-expanded') === 'false', failed.textContent);
      line.click();
      return until(function () { return !!failed.querySelector('.ca-schedlog-said'); }, 3000, 'the run opened');
    })
    .then(function () {
      var failed = q('.ca-schedinsp .ca-schedlog-run.is-failed');
      var said = failed.querySelector('.ca-schedlog-said');
      check('opened, it says all it said, which can be selected', said.textContent === 'It couldn’t start: claude is at its limit until 11:00.\nAuto found no other account it may use.' && getComputedStyle(said).userSelect !== 'none' && failed.querySelector('.ca-schedlog-line').getAttribute('aria-expanded') === 'true', said.textContent);
      all('.ca-schedinsp > .ca-reply-queue .ca-hotkey').filter(function (b) { return b.textContent === 'Edit'; })[0].click();
      return until(function () { return q('.ca-scheddlg'); }, 3000, 'its dialog');
    })
    .then(function () {
      var seg = q('.ca-scheddlg [aria-label="Runs on"]');
      var picked = seg && seg.querySelector('[aria-pressed="true"], [aria-checked="true"], .is-on, .is-active');
      check('its dialog says which of your machines run it', !!seg && !!picked && picked.textContent === 'One of my machines', seg ? seg.outerHTML.slice(0, 300) : 'no field');
      check('and which it prefers', !!q('.ca-scheddlg select[aria-label="The machine it prefers"]'), q('.ca-scheddlg').textContent.slice(0, 200));
      var every = Array.prototype.slice.call(seg.querySelectorAll('button')).filter(function (b) { return b.textContent === 'Every machine'; })[0];
      every.click();
      return until(function () { return every.getAttribute('aria-checked') === 'true'; }, 3000, 'Every machine picked');
    })
    .then(function () {
      check('one every machine runs prefers none', !q('.ca-scheddlg select[aria-label="The machine it prefers"]'), '');
      var n = sent('schedule_op').length;
      q('.ca-scheddlg button[type="submit"]').click();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'the save');
    })
    .then(function () {
      var s = last('schedule_op').op.schedule || {};
      check('saving keeps it shared, as it was changed', s.runsOn && s.runsOn.kind === 'every' && s.name === 'Morning triage', JSON.stringify(s.runsOn));
      return until(function () { return !q('.ca-scheddlg'); }, 3000, 'the dialog to close');
    })
    .then(function () {
      q('.ca-listbar-add').click();
      return until(function () { return q('.ca-scheddlg'); }, 3000, 'the dialog');
    })
    .then(function () {
      type(q('.ca-scheddlg input[placeholder="Morning triage"]'), 'Nightly review');
      type(q('.ca-scheddlg input[aria-label="Times"]'), 'every 2h');
      return until(function () { return /every 2h\. Next:/.test(q('.ca-scheddlg').textContent); }, 3000, 'the time read back');
    })
    .then(function () {
      check('the time is read back as it’s written', true);
      var box = q('.ca-scheddlg textarea[aria-label="What it\'s told each run"]');
      type(box, 'Review what merged today.');
      box.dispatchEvent(new FocusEvent('blur'));
      box.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
      var where = q('.ca-scheddlg .ca-fieldpick-btn');
      check('a new one starts in the project’s worktree', where.textContent.indexOf('General chat') < 0, where.textContent);
      where.click();
      return until(function () { return q('.ca-fieldpick .ca-picker-filter'); }, 3000, 'the worktree menu');
    })
    .then(function () {
      // General chat's id is empty, and ⏎ still picks it.
      var filter = q('.ca-fieldpick .ca-picker-filter');
      type(filter, 'general chat');
      return wait(50).then(function () {
        filter.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
        return until(function () { return !q('.ca-fieldpick .ca-picker'); }, 3000, 'the worktree menu to close');
      });
    })
    .then(function () {
      var where = q('.ca-scheddlg .ca-fieldpick-btn');
      check('⏎ on General chat makes it a chat of its own', where.textContent.indexOf('General chat') >= 0, where.textContent);
      return wait(50);
    })
    .then(function () {
      var n = sent('schedule_op').length;
      q('.ca-scheddlg button[type="submit"]').click();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'the save');
    })
    .then(function () {
      var op = last('schedule_op').op;
      var s = op.schedule || {};
      check('saving sends the schedule', op.op === 'save' && s.name === 'Nightly review' && s.when.kind === 'time' && s.when.rule === 'every 2h', JSON.stringify(op));
      check('with what it’s told', s.run && s.run.prompt === 'Review what merged today.', JSON.stringify(s.run));
      check('in no worktree, as it was picked', s.run && s.run.folder === '', JSON.stringify(s.run));
      return until(function () { return !q('.ca-scheddlg'); }, 3000, 'the dialog to close');
    })
    .then(function () {
      q('.ca-listbar-add').click();
      return until(function () { return q('.ca-scheddlg'); }, 3000, 'the dialog again');
    })
    .then(function () {
      type(q('.ca-scheddlg input[placeholder="Morning triage"]'), 'Nudge');
      all('.ca-scheddlg .ca-segctl button').filter(function (b) { return b.textContent === 'A session'; })[0].click();
      return until(function () { return q('.ca-fieldpick-btn[aria-label="The session it sends to"]'); }, 3000, 'the session field');
    })
    .then(function () {
      var field = q('.ca-fieldpick-btn[aria-label="The session it sends to"]');
      check('the session field starts empty', field.textContent.indexOf('Pick a session') >= 0, field.textContent);
      all('.ca-scheddlg .ca-fieldpick-btn')[1].click();
      return until(function () { return q('.ca-fieldpick .ca-picker'); }, 3000, 'the worktree menu');
    })
    .then(function () {
      // A press on the other field's button closes this menu as it opens that one.
      var field = q('.ca-fieldpick-btn[aria-label="The session it sends to"]');
      press(field);
      field.click();
      return until(function () { return q('.ca-fieldpick .ca-picker-opt .ca-picker-trail'); }, 3000, 'the sessions');
    })
    .then(function () {
      check('one menu is open at a time', all('.ca-picker').length === 1, all('.ca-picker').length + ' open');
      return wait(10);
    })
    .then(function () {
      var opts = all('.ca-fieldpick .ca-picker-opt');
      check('it lists sessions with how long since each did anything', opts.length > 1 && opts.every(function (o) { return !!o.querySelector('.ca-picker-trail'); }), opts.length + ' options');
      var worked = opts.filter(function (o) { return o.querySelector('.ca-picker-detail').textContent.indexOf('General chat') !== 0; })[1];
      if (!worked) throw new Error('no session in a worktree to pick');
      var title = worked.querySelector('.ca-picker-title').textContent;
      var detail = worked.querySelector('.ca-picker-detail').textContent;
      note('picking: ' + title + ' (' + detail + ')');
      var filter = q('.ca-fieldpick .ca-picker-filter');
      type(filter, 'zzqx nothing like it');
      check('a filter that finds nothing says so', /No session matches/.test(q('.ca-fieldpick .ca-picker').textContent), q('.ca-fieldpick .ca-picker').textContent);
      type(filter, title);
      return wait(50).then(function () {
        var shown = all('.ca-fieldpick .ca-picker-opt');
        var at = shown.findIndex(function (o) { return o.querySelector('.ca-picker-title').textContent === title && o.querySelector('.ca-picker-detail').textContent === detail; });
        check('typing its title narrows the list to it', shown.length < opts.length && at >= 0, shown.length + ' of ' + opts.length);
        // ↓ to it, past any other session its title's words find, then ⏎.
        for (var i = 0; i < at; i++) filter.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
        return wait(50);
      }).then(function () {
        filter.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
        return until(function () { return !q('.ca-fieldpick .ca-picker'); }, 3000, 'the menu to close');
      }).then(function () { return wait(50); }).then(function () { return title; });
    })
    .then(function (title) {
      var field = q('.ca-fieldpick-btn[aria-label="The session it sends to"]');
      check('⏎ picks it, and the field says it', field.textContent.indexOf(title) >= 0 && document.activeElement === field, field.textContent);
      var where = all('.ca-scheddlg .ca-fieldpick-btn')[1];
      check('and brings its worktree', !!where && where.textContent.indexOf('No worktree') < 0 && where.textContent.indexOf('In') === 0, where ? where.textContent : 'none');
      type(q('.ca-scheddlg textarea[aria-label="What it sends"]'), 'Carry on.');
      var n = sent('schedule_op').length;
      q('.ca-scheddlg button[type="submit"]').click();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'the save');
    })
    .then(function () {
      var run = (last('schedule_op').op.schedule || {}).run || {};
      check('saving sends to that session, in its worktree', run.to === 'session' && run.session !== '' && run.folder !== '', JSON.stringify(run));
      return until(function () { return !q('.ca-scheddlg'); }, 3000, 'the dialog to close');
    })
    .then(done)
    .catch(stopped);
})();
