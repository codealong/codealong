// Checks a bot's face and its settings (BotDialog.tsx; bots/mod.rs `Bot::drawn`, emblems.rs
// `Store::of_bot`, `suggest_for_bot`): a bot whose face is drawn shows its picture beside its
// session's title; its session's bot chip opens its settings, which show the picture with ↻, which
// asks for another once saved; a bot with an emoji can have its face drawn instead, and be paused
// from the switch at the top; a new bot gets an emoji picked for its name as it's named, ↻ for the
// next, and one you type stays when the name changes.
// @fixture-run: PREVIEW_EMBLEMS=drawn scripts/preview.sh sessions '' scripts/preview/bot-face-check.js
(function () {
  window.__BOTS__ = { drawn: true };
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var saves = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'save'; }).map(function (o) { return o.bot; }); };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var dialog = function () { return q('.ca-botdlg'); };
  var emoji = function () { return q('.ca-botdlg-faceslot input', dialog()); };
  var again = function () { return q('.ca-botdlg-again', dialog()); };
  var said = function () { return (q('.ca-botdlg-facesaid', dialog()) || {}).textContent || ''; };
  var type = function (input, text) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, text);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  var nameField = function () { return q('.ca-botdlg-name input', dialog()); };
  say('bot face check: waiting for Sessions');
  until(function () { return rowOf('claude:claude:api-openapi'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      var img = q('img.ca-emblem', row);
      check('its session shows the bot’s picture', !!img && /stamp\.png/.test(img.getAttribute('src') || ''), (q('.ca-agentline-text', row) || row).innerHTML.slice(0, 400));
      press(row);
      return until(function () { return q('.ca-sessinsp-head .ca-botchip'); }, 5000, 'its bot chip');
    })
    .then(function (chip) {
      chip.click();
      return until(dialog, 5000, 'its settings');
    })
    .then(function (dlg) {
      check('its face is its picture', /stamp\.png/.test((q('.ca-botdlg-faceslot img.ca-emblem', dlg) || {}).src || ''));
      check('drawn, as it says', /draws it as a robot/.test(said()), said());
      check('↻ draws another', !!again() && !again().disabled && /Draw another/.test(again().getAttribute('title') || ''));
      again().click();
      return until(function () { return again().disabled && /another once you save/.test(said()); }, 3000, '↻ taken').then(function () {
        buttonOf(dialog(), 'Save').click();
        return until(function () { return saves().length === 1 && !dialog(); }, 5000, 'the bot saved');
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
      return until(dialog, 5000, 'the other bot’s settings');
    })
    .then(function (dlg) {
      check('a bot with an emoji shows it', emoji() && emoji().value === '🚀', emoji() && emoji().value);
      check('and no picture', !q('.ca-botdlg-faceslot img', dlg));
      check('its emoji isn’t picked again for its name', sent('bot_emoji').length === 0, JSON.stringify(sent('bot_emoji')));
      var on = q('.ca-botdlg-state [aria-checked="true"]', dlg);
      check('its top says it’s on', !!on && on.textContent === 'On', on && on.textContent);
      // Named once the settings are read: the account `[emblems]` draws with (setup.ts `drawingAccount`).
      return until(function () { return all('button', q('.ca-botdlg-facesaid', dialog())).filter(function (b) { return /^Have .* draw it$/.test(b.textContent) && !/an account/.test(b.textContent); })[0]; }, 5000, 'drawing it offered by the account that draws');
    })
    .then(function (drawIt) {
      drawIt.click();
      buttonOf(q('.ca-botdlg-state', dialog()), 'Paused').click();
      return wait(50).then(function () {
        check('which says who draws it, and as what', /draws it as a robot from its name and standing prompt/.test(said()), said());
        buttonOf(dialog(), 'Save').click();
        return until(function () { return saves().length === 2 && !dialog(); }, 5000, 'the other bot saved');
      });
    })
    .then(function () {
      var bot = saves()[1];
      check('saved with its face drawn, and paused', bot.id === 'b-rel' && typeof bot.drawn === 'number' && bot.emoji === '🚀' && bot.paused === true, JSON.stringify({ id: bot.id, drawn: bot.drawn, emoji: bot.emoji, paused: bot.paused }));
      q('.ca-listbar-newbot').click();
      return until(dialog, 5000, 'a new bot’s settings');
    })
    .then(function (dlg) {
      check('a new bot has no Its work', !q('#ca-botdlg-work-tab', dlg));
      type(nameField(), 'Security obligations');
      return until(function () { return emoji() && emoji().value === '🛡️'; }, 5000, 'an emoji picked for its name');
    })
    .then(function () {
      var asked = sent('bot_emoji');
      check('picked for the name it was given', asked.length === 1 && asked[0].bot.name === 'Security obligations', JSON.stringify(asked));
      again().click();
      return until(function () { return emoji().value === '🔐'; }, 3000, '↻ the next one');
    })
    .then(function () {
      check('↻ asks nothing more', sent('bot_emoji').length === 1, JSON.stringify(sent('bot_emoji')));
      type(emoji(), '🦉');
      type(nameField(), 'Security and compliance');
      return wait(1500);
    })
    .then(function () {
      check('one you type stays when the name changes', emoji().value === '🦉' && sent('bot_emoji').length === 1, emoji().value);
      done();
    }, stopped);
})();
