// Checks the microphone in the box of a bot with no session (BotFace.tsx `BotBox`), as a session's
// box has it (talk.ts `enterEndsTalk`): a click begins a press; ⏎ while it listens ends it rather
// than sending what the box held, and while its last words settle does nothing; once it's over,
// ⏎ sends to the bot.
// @fixture-run: PREVIEW_VOICE=1 PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/bot-box-talk-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var id = 0;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args) {
    if (cmd !== 'talk') return real.apply(this, arguments);
    window.__calls.push([cmd, args]);
    if (!args.on || args.drop != null) return Promise.resolve(null);
    id += 1;
    return Promise.resolve(id);
  };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var box = function () { return q('.ca-botinsp .ca-botbox-text'); };
  var mic = function () { return q('.ca-botinsp .ca-composer-mic'); };
  var on = function () { return !!mic() && mic().getAttribute('aria-pressed') === 'true'; };
  var setText = function (el, text) {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(el, text);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  var talk = function (over) { window.__emit('talk', Object.assign({ id: id, phase: 'listening', to: 'looking', text: '', level: 0.3 }, over)); };
  var talks = function () { return sent('talk').length; };
  var sends = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'send'; }); };
  var enter = function () { box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); };
  say('bot box talk check: waiting for Release captain’s row');
  until(function () { return rowOf('bot:b-rel'); }, 20000, 'Release captain’s row')
    .then(function (row) {
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return until(function () { return box() && mic(); }, 5000, 'its box and its microphone');
    })
    .then(function () {
      check('with voice on, its box has a microphone', mic().getAttribute('aria-label') === 'Dictate');
      setText(box(), 'Draft the notes');
      mic().click();
      return until(function () { return talks() === 1; }, 3000, 'the press begun');
    })
    .then(function () {
      talk({});
      return until(on, 3000, 'the microphone listening');
    })
    .then(function () {
      enter();
      return until(function () { return talks() === 2; }, 3000, 'the press ended');
    })
    .then(function () {
      check('⏎ while it listens ends the press', sent('talk')[1].on === false, JSON.stringify(sent('talk')[1]));
      check('and sends nothing to the bot', sends().length === 0, JSON.stringify(sends()));
      talk({ phase: 'settling', text: 'for v2.15' });
      return wait(100);
    })
    .then(function () {
      enter();
      return wait(150);
    })
    .then(function () {
      check('while its last words settle ⏎ does nothing', sends().length === 0 && talks() === 2, sends().length + ' sent, ' + talks() + ' asked');
      window.__emit('talked', { id: id, text: 'for v2.15' });
      talk({ phase: 'done', text: 'for v2.15' });
      return until(function () { return !on(); }, 3000, 'the press over');
    })
    .then(function () {
      enter();
      return until(function () { return sends().length === 1; }, 3000, 'sent once it’s over');
    })
    .then(function () {
      check('once it’s over, ⏎ sends to the bot', sends()[0].id === 'b-rel', JSON.stringify(sends()[0]));
      done();
    }, stopped);
})();
