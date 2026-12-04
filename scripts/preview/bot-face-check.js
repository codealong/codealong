// Checks a bot's face (BotDialog.tsx; bots/mod.rs `Bot::drawn`, emblems.rs `Store::of_bot`): a bot
// whose face is drawn shows its picture beside its session's title and in its panel, and its
// dialog shows the picture with Draw again, which asks for another once saved; a bot with an emoji
// can have its face drawn instead.
// @fixture-run: PREVIEW_EMBLEMS=drawn scripts/preview.sh sessions '' scripts/preview/bot-face-check.js
(function () {
  window.__BOTS__ = { drawn: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var saves = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'save'; }).map(function (o) { return o.bot; }); };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var faceSeg = function (dlg) { return q('[aria-label="Its face"]', dlg); };
  var onFace = function (dlg) { var on = q('[aria-checked="true"]', faceSeg(dlg)); return on ? on.textContent : ''; };
  say('bot face check: waiting for Sessions');
  until(function () { return rowOf('claude:claude:api-openapi'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      var img = q('img.ca-emblem', row);
      check('its session shows the bot’s picture', !!img && /stamp\.png/.test(img.getAttribute('src') || ''), (q('.ca-agentline-text', row) || row).innerHTML.slice(0, 400));
      press(row);
      return until(function () { return all('.ca-botface-seg button').filter(function (b) { return b.textContent === 'Bot'; })[0]; }, 5000, 'its Bot switch');
    })
    .then(function (bot) {
      bot.click();
      return until(function () { return q('.ca-botface-wrap .ca-botface'); }, 5000, 'its bot in the conversation’s place');
    })
    .then(function (face) {
      var edit = buttonOf(face, 'Edit');
      check('its bot has Edit', !!edit);
      edit.click();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its dialog');
    })
    .then(function (dlg) {
      check('its face is drawn', /^Drawn/.test(onFace(dlg)), onFace(dlg));
      check('its dialog shows its picture', /stamp\.png/.test((q('.ca-botdlg-faces img.ca-emblem', dlg) || {}).src || ''));
      var again = buttonOf(dlg, 'Draw again');
      check('it offers Draw again', !!again);
      again.click();
      return until(function () { return buttonOf(q('.ca-botdlg'), 'Drawn again once saved'); }, 3000, 'Draw again taken').then(function () {
        buttonOf(q('.ca-botdlg'), 'Save').click();
        return until(function () { return saves().length === 1 && !q('.ca-botdlg'); }, 5000, 'the bot saved');
      });
    })
    .then(function () {
      var bot = saves()[0];
      check('saved asking for another picture', bot.id === 'b-sec' && typeof bot.drawn === 'number' && Date.now() - bot.drawn < 60e3, JSON.stringify({ id: bot.id, drawn: bot.drawn }));
      rightClick(rowOf('bot:b-rel'));
      return wait(100);
    })
    .then(function () {
      menuItem('Edit bot…')();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'the other bot’s dialog');
    })
    .then(function (dlg) {
      check('a bot with an emoji shows it', onFace(dlg) === 'Its emoji', onFace(dlg));
      check('and no picture or Draw again', !q('.ca-botdlg-faces img', dlg) && !buttonOf(dlg, 'Draw again'));
      // Named once the settings are read: the account `[emblems]` draws with (setup.ts `drawingAccount`).
      var drawnBy = function () { return all('button', faceSeg(dlg)).filter(function (b) { return /^Drawn by /.test(b.textContent); })[0]; };
      return until(drawnBy, 5000, 'its face drawn by the account that draws').then(function (drawn) { return { dlg: dlg, drawn: drawn }; });
    })
    .then(function (it) {
      var dlg = it.dlg;
      it.drawn.click();
      return wait(50).then(function () {
        check('which says who draws it, and from what', /draws it a picture from its name and standing prompt/.test(q('.ca-botdlg-face small', dlg).textContent), q('.ca-botdlg-face small', dlg).textContent);
        buttonOf(dlg, 'Save').click();
        return until(function () { return saves().length === 2; }, 5000, 'the other bot saved');
      });
    })
    .then(function () {
      var bot = saves()[1];
      check('saved with its face drawn', bot.id === 'b-rel' && typeof bot.drawn === 'number' && bot.emoji === '🚀', JSON.stringify({ id: bot.id, drawn: bot.drawn, emoji: bot.emoji }));
      done();
    }, stopped);
})();
