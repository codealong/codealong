// Checks deleting a bot (bots.ts `deleteWords`, `deleteBot`; MainDialogs.tsx `BotDialogHost`): its
// row's menu has Delete bot…, which asks first, saying its notes stay (and its session, where it
// has one, is marked done once its turn is over), and naming the schedules that wake it, which go
// with it; Cancel deletes nothing, and Delete bot removes it with them, those it named (bots/mod.rs
// `Op::Remove`, `with_schedules`, `shown`). A bot whose row is its session's has Delete bot… in that
// menu, after Edit bot…. Bot settings has Delete bot… too, which asks the same in their place:
// Cancel goes back to them as they were left. Once Delete bot is pressed, neither Cancel nor Escape
// puts the question away until it's done.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-delete-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotsBand.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var confirmDialog = function () { return all('.ca-dialog').filter(function (d) { return /^Delete Release captain\?/.test((q('.ca-dialog-title, h2', d) || {}).textContent || ''); })[0]; };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var typeName = function (text) {
    var input = q('input.ca-botdlg-name');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, text);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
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
      check('it says its notes stay, with no session to mark done', /Its notes stay in its folder/.test(said) && !/marked done/.test(said), said);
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
      typeName('Release captain 2');
      del.click();
      return until(confirmDialog, 5000, 'the same question, from its settings');
    })
    .then(function (dlg) {
      check('asked in their place', !q('.ca-botdlg'));
      buttonOf(dlg, 'Cancel').click();
      return until(function () { return q('.ca-botdlg'); }, 3000, 'its settings back');
    })
    .then(function () {
      check('Cancel goes back to its settings as they were left', q('input.ca-botdlg-name').value === 'Release captain 2', q('input.ca-botdlg-name').value);
      buttonOf(q('.ca-botdlg'), 'Delete bot…').click();
      return until(confirmDialog, 5000, 'asked again');
    })
    .then(function (dlg) {
      window.__BOT_OP_DELAY__ = 1000;
      buttonOf(dlg, 'Delete bot').click();
      return wait(150).then(function () {
        check('while it deletes, Cancel waits', buttonOf(dlg, 'Cancel').disabled);
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        return wait(150);
      }).then(function () {
        check('and Escape doesn’t put it away', !!confirmDialog());
        window.__BOT_OP_DELAY__ = 0;
        return until(function () { return removes().length === 1 && !confirmDialog(); }, 5000, 'deleted');
      });
    })
    .then(function () {
      var r = removes()[0];
      check('removed with the schedules it named', r.id === 'b-rel' && r.with_schedules === true && JSON.stringify(r.shown) === '["s-bot-rel"]', JSON.stringify(r));
      // A bot whose row is its session's: in that menu, after Edit bot….
      rightClick(rowOf('claude:claude:api-openapi'));
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      check('its session’s menu has Delete bot… after Edit bot…', labels.indexOf('Delete bot…') === labels.indexOf('Edit bot…') + 1, labels.join(' | '));
      menuItem('Delete bot…')();
      return until(function () { return all('.ca-dialog').filter(function (d) { return /^Delete Security obligations\?/.test(d.textContent); })[0]; }, 5000, 'asked about Security obligations');
    })
    .then(function (dlg) {
      check('saying its session is marked done', /Its session is marked done once its turn is over, and its notes stay in its folder/.test(dlg.textContent), dlg.textContent.slice(0, 300));
      check('naming what goes with it', /schedules that wake it/.test(dlg.textContent), dlg.textContent.slice(0, 300));
      done();
    }, stopped);
})();
