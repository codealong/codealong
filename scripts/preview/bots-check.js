// Checks bots in Sessions (bots.ts, BotFace.tsx): they lead the list under Bots, a bot's session
// with its helpers under it and a bot with no session as a stand-in, which is no session; the
// stand-in's panel is the bot's (its standing prompt, what wakes it, its notes and its earlier
// sessions), its box writes to the bot, and its menu is the bot's (Wake now, Pause bot, Edit bot…),
// asking nothing of a session; a bot's session's header says whose it is, and switches between its
// conversation and its bot; its menu starts it afresh as the bot's, and opens the bot's settings.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bots-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var botOps = function () { return sent('bot_op').map(function (a) { return a.op; }); };
  say('bots check: waiting for Sessions');
  until(function () { return rowOf('bot:b-rel'); }, 20000, 'the bot with no session’s row')
    .then(function (stand) {
      var section = q('.ca-orchestrators');
      check('the bots lead the list under Bots', /Bots/.test(q('.ca-bay', section).textContent), q('.ca-bay', section).textContent);
      check('a bot with no session says what wakes it', /No session · wakes/.test(stand.textContent), stand.textContent);
      var live = rowOf('claude:claude:api-openapi');
      check('a bot’s session is listed under Bots', !!live && /Security obligations/.test(live.textContent));
      var nested = all('.ca-orchestrators .ca-lane.is-nested').map(function (r) { return r.textContent; });
      check('its helpers are under it', nested.some(function (t) { return /Rotate the staging API keys/.test(t); }) && nested.some(function (t) { return /Check branch protection/.test(t); }), nested.join(' | '));
      var keys = all('[id^="row-"]').map(function (r) { return r.id; });
      check('its session is listed once', keys.filter(function (k) { return /::claude:claude:api-openapi$/.test(k); }).length === 1, keys.join(' '));
      press(stand);
      return until(function () { return q('.ca-botinsp'); }, 5000, 'the bot’s own panel');
    })
    .then(function (panel) {
      check('its panel says what it’s named by', /bot:release/.test(panel.textContent), panel.textContent.slice(0, 200));
      check('it has its standing prompt', /release captain/.test(q('.ca-schedinsp-prompt', panel).textContent));
      check('it lists the schedules that wake it', /Monday release prep/.test(panel.textContent));
      check('it shows its earlier sessions', /Session 6/.test(panel.textContent) && /marked done/.test(panel.textContent));
      check('no session’s conversation is asked for', sent('session_page').every(function (a) { return !/^bot:/.test(a.key); }), JSON.stringify(sent('session_page').map(function (a) { return a.key; })));
      return until(function () { return all('.ca-botface-notes', panel)[0]; }, 5000, 'its notes').then(function (notes) {
        check('it shows the start of its notes', /Staging API keys/.test(notes.textContent), notes.textContent);
        var box = q('.ca-botbox-text', panel);
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'Draft the notes for v2.15');
        box.dispatchEvent(new Event('input', { bubbles: true }));
        return wait(50).then(function () {
          box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
          return until(function () { return botOps().some(function (o) { return o.op === 'send'; }); }, 5000, 'a message sent to it');
        });
      });
    })
    .then(function () {
      var send = botOps().filter(function (o) { return o.op === 'send'; })[0];
      check('its box writes to the bot', send.id === 'b-rel' && send.text === 'Draft the notes for v2.15', JSON.stringify(send));
      rightClick(rowOf('bot:b-rel'));
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      ['Wake now', 'Pause bot', 'Edit bot…'].forEach(function (l) { check('its menu has ' + l, labels.indexOf(l) >= 0, labels.join(' | ')); });
      ['Mark as done', 'Archive', 'Pin'].forEach(function (l) { check('its menu has no ' + l, labels.indexOf(l) < 0, labels.join(' | ')); });
      menuItem('Wake now')();
      return until(function () { return botOps().some(function (o) { return o.op === 'fresh' && o.id === 'b-rel'; }); }, 5000, 'Wake now asked of the bot');
    })
    .then(function () {
      press(rowOf('claude:claude:api-openapi'));
      return until(function () { return q('.ca-sessinsp-kin.is-bot'); }, 5000, 'its session’s bot line');
    })
    .then(function (line) {
      check('its session’s header says whose it is', /bot:security/.test(line.textContent) && /session 14/.test(line.textContent), line.textContent);
      check('its chips say which session it is', /Session 14/.test(q('.ca-botchips').textContent), q('.ca-botchips').textContent);
      var bot = all('.ca-botface-seg button').filter(function (b) { return b.textContent === 'Bot'; })[0];
      bot.click();
      return until(function () { return q('.ca-botface-wrap .ca-botface'); }, 5000, 'its bot in the conversation’s place');
    })
    .then(function (face) {
      check('its bot shows what wakes it', /Weekday sweep/.test(face.textContent) && /Vulnerability scan/.test(face.textContent), face.textContent.slice(0, 300));
      check('and the sessions before this one', /Session 13/.test(face.textContent) && /gone on long enough/.test(face.textContent) && /started afresh/.test(face.textContent));
      check('the conversation isn’t drawn meanwhile', !q('.ca-sessinsp .ca-thread-said'));
      rightClick(rowOf('claude:claude:api-openapi'));
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      check('its session’s menu starts it afresh', labels.indexOf('Start afresh') >= 0, labels.join(' | '));
      check('and edits its bot, at its top', labels.indexOf('Edit bot…') === labels.indexOf('Start afresh') + 1, labels.join(' | '));
      menuItem('Start afresh')();
      return until(function () { return botOps().some(function (o) { return o.op === 'fresh' && o.id === 'b-sec'; }); }, 5000, 'its bot asked to start afresh');
    })
    .then(function () {
      check('as its bot', true);
      rightClick(rowOf('claude:claude:api-openapi'));
      return wait(100);
    })
    .then(function () {
      menuItem('Edit bot…')();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its bot’s settings');
    })
    .then(function (dlg) {
      check('Edit bot… opens its bot’s settings', /Security obligations/.test((q('.ca-botdlg-name input', dlg) || {}).value || ''), (q('.ca-botdlg-name input', dlg) || {}).value);
      done();
    }, stopped);
})();
