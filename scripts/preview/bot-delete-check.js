// Checks deleting a bot (bots.ts `deleteWords`, `deleteBot`; MainDialogs.tsx `BotDialogHost`): its
// row's menu has Delete bot…, which asks first, saying its session goes on and its notes stay, and
// naming the schedules that wake it, which go with it; Cancel deletes nothing, and Delete bot
// removes it with them (bots/mod.rs `Op::Remove`, `with_schedules`). Bot settings has Delete bot…
// too, which asks the same.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-delete-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var confirmDialog = function () { return all('.ca-dialog').filter(function (d) { return /^Delete Release captain\?/.test((q('.ca-dialog-title, h2', d) || {}).textContent || ''); })[0]; };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var removes = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'remove'; }); };
  say('bot delete check: waiting for Sessions');
  until(function () { return rowOf('bot:b-rel'); }, 20000, 'Release captain’s row')
    .then(function (row) {
      rightClick(row);
      return wait(100);
    })
    .then(function () {
      check('its menu has Delete bot… last', menuLabels().slice(-1)[0] === 'Delete bot…', menuLabels().join(' | '));
      menuItem('Delete bot…')();
      return until(confirmDialog, 5000, 'the question');
    })
    .then(function (dlg) {
      var said = dlg.textContent;
      check('it says its session and notes stay', /Its session goes on as one of yours, and its notes stay in its folder/.test(said), said);
      check('and names the schedule that goes with it', /“Monday release prep”, is deleted with it/.test(said), said);
      buttonOf(dlg, 'Cancel').click();
      return until(function () { return !confirmDialog(); }, 3000, 'put away');
    })
    .then(function () {
      check('Cancel deletes nothing', removes().length === 0, JSON.stringify(removes()));
      rightClick(rowOf('bot:b-rel'));
      return wait(100);
    })
    .then(function () {
      menuItem('Edit bot…')();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its settings');
    })
    .then(function (dlg) {
      var del = buttonOf(dlg, 'Delete bot…');
      check('its settings have Delete bot…', !!del);
      del.click();
      return until(confirmDialog, 5000, 'the same question, from its settings');
    })
    .then(function (dlg) {
      check('its settings are put away for it', !q('.ca-botdlg'));
      buttonOf(dlg, 'Delete bot').click();
      return until(function () { return removes().length === 1 && !confirmDialog(); }, 5000, 'deleted');
    })
    .then(function () {
      var r = removes()[0];
      check('removed with the schedules that wake it', r.id === 'b-rel' && r.with_schedules === true, JSON.stringify(r));
      done();
    }, stopped);
})();
