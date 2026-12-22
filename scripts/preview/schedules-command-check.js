// Checks command-only schedules (`To::Command`) in SchedulesView, SchedulePanel and
// ScheduleDialog: its row describes the command it runs, its panel renders the command block and
// `Ran` runs without agent settings, and the dialog switches to Run command, hides agent-only
// options, and saves `run.to === 'command'` with `run.command`.
// @fixture-run: PREVIEW_SCHEDULES=scripts/preview/schedules-sample.json scripts/preview.sh schedules '' scripts/preview/schedules-command-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  // What a schedule does: a two-line row's, which one line leaves to the panel.
  localStorage.setItem('codealong.scheduleRows', 'two');
  var rows = function () { return all('.ca-schedrow'); };
  var named = function (name) { return rows().filter(function (r) { return r.querySelector('.ca-schedrow-name').textContent === name; })[0]; };
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  };

  say('schedules command check: waiting for Prune old worktrees');
  until(function () { return !!named('Prune old worktrees'); }, 20000, 'the sample command schedule')
    .then(function () {
      var row = named('Prune old worktrees');
      check('row says what command it runs', row.textContent.indexOf('Runs `python3 scripts/prune-worktrees.py') >= 0, row.textContent);
      press(row);
      return until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Prune old worktrees'; }, 3000, 'its panel');
    })
    .then(function () {
      var panel = q('.ca-schedinsp');
      check('panel says it runs a shell command with no agent session', panel.textContent.indexOf('Runs a shell command, with no agent session.') >= 0, panel.textContent.slice(0, 400));
      var code = panel.querySelector('.ca-schedinsp-code');
      check('panel renders the command in a code block, not a prompt box', !!code && code.textContent.indexOf('prune-worktrees.py') >= 0 && !panel.querySelector('.ca-schedinsp-prompt'), code ? code.textContent : 'no code');
      check('runs show the Ran outcome and output', panel.querySelectorAll('.ca-schedlog-run.is-ran').length === 2 && panel.textContent.indexOf('Removed 2 idle worktrees') >= 0, panel.textContent.slice(300));
      all('.ca-schedinsp > .ca-reply-queue .ca-hotkey').filter(function (b) { return b.textContent === 'Edit'; })[0].click();
      return until(function () { return q('.ca-scheddlg'); }, 3000, 'its dialog');
    })
    .then(function () {
      var dlg = q('.ca-scheddlg');
      var cmdSeg = all('.ca-segctl button', dlg).filter(function (b) { return b.textContent === 'Run command'; })[0];
      check('dialog has Run command selected and hides Quiet / Keep notes', !!cmdSeg && cmdSeg.getAttribute('aria-checked') === 'true' && dlg.textContent.indexOf('Keep notes between runs') < 0 && dlg.textContent.indexOf('Quiet') < 0, dlg.textContent.slice(0, 500));
      var box = q('textarea[aria-label="Command to run when triggered"]', dlg);
      check('dialog edits the command in its box', !!box && box.value.indexOf('prune-worktrees.py') >= 0, box ? box.value : 'no box');
      var n = sent('schedule_op').length;
      q('button[type="submit"]', dlg).click();
      return until(function () { return sent('schedule_op').length > n; }, 3000, 'the save');
    })
    .then(function () {
      var s = last('schedule_op').op.schedule || {};
      check('saving preserves to=command and command text', s.run && s.run.to === 'command' && s.run.command.indexOf('prune-worktrees.py') >= 0, JSON.stringify(s.run));
      done();
    })
    .catch(function (e) {
      check('schedules command check finished', false, String(e));
      done();
    });
})();
