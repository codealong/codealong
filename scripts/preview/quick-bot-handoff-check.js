// Checks handing a prompt to a project's default bot, listed first under Or send it to at once,
// ⏎ staying Start's and ⌘1 the bot's; Send to's top Bots group (including
// stand-in bots), stand-in bot search, and Improve Codealong routing through the default bot
// (quickBots.ts, Quick.tsx, QuickRows.tsx).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-bot-handoff-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'Northwind');
  localStorage.removeItem('codealong.quick.archived');
  var PROMPT = 'Tighten the spacing on the settings cards';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'search_text') return Promise.resolve({ hits: [], building: false, off: false });
    if (cmd === 'route_quick') return new Promise(function () {}); // never resolves: proves the bot needs no Jev wait
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.decisions = Object.assign({}, board.decisions, { quick_panel: true });
      board.projects = (board.projects || []).map(function (proj) {
        return proj.name === 'Northwind' ? Object.assign({}, proj, { defaultBot: 'b-sec' }) : proj;
      });
      return board;
    });
  };

  var input = function () { return document.querySelector('.ca-quick-input textarea'); };
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-quick-scroll .ca-quick-row')); };
  var groups = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-quick-glabel')).map(function (g) { return g.textContent.trim(); }); };
  var cmdF = function () { key(input(), { key: 'f', code: 'KeyF', metaKey: true }); };

  say('quick bot handoff check: waiting for quick panel');
  until(function () { return !!input() && rows().length > 0; }, 20000, 'quick panel rows')
    .then(function () { return wait(250); })
    .then(function () {
      // 1. Search finds a stand-in bot with no session (`Release captain`, `b-rel`).
      type(input(), 'release captain');
      return until(function () { return rows().some(function (r) { return /Release captain/.test(r.textContent); }); }, 5000, 'stand-in bot search result');
    })
    .then(function () {
      var rel = rows().find(function (r) { return /Release captain/.test(r.textContent); });
      check('searching finds a stand-in bot with no session', !!rel && /bot:release/.test(rel.textContent), rel && rel.textContent);
      // 2. Typing a prompt lists the default bot first at once, without waiting for Jev.
      type(input(), PROMPT);
      return until(function () { return rows().length > 0 && /Security obligations/.test(rows()[0].textContent); }, 5000, 'the default bot’s row');
    })
    .then(function () {
      var first = rows()[0];
      check('the default bot is first of who could take it, without waiting for Jev', /^Or send it to/.test(groups()[0]) && /1 ahead of this/.test(first.textContent) && /bot:security/.test(first.title), groups()[0] + ': ' + first.textContent + ' / ' + first.title);
      check('its key is ⌘1, and ⏎ is Start’s', /⌘\s*1/.test(first.textContent) && !first.classList.contains('is-active') && quickBox.lit(), first.textContent);
      // 3. Send to (⌘F) puts Bots group at the top with both live and stand-in bots, no duplicate session below.
      cmdF();
      return until(function () { return groups().some(function (g) { return /^Bots/.test(g); }); }, 5000, 'Send to Bots group');
    })
    .then(function () {
      var gs = groups();
      check('Send to puts Bots group at the top', /^Bots/.test(gs[0]), gs.join(' | '));
      var botSection = document.querySelectorAll('.ca-quick-group')[0];
      var botText = botSection ? botSection.textContent : '';
      check('Bots group leads with the project’s default bot', /Security obligations/.test(botText) && /1 ahead of this/.test(botText), botText);
      var sendSection = Array.prototype.slice.call(document.querySelectorAll('.ca-quick-group')).find(function (g) { return /^Send to/i.test((g.querySelector('.ca-quick-glabel') || {}).textContent || ''); });
      check('bot session is not duplicated under Send to', !sendSection || !/Security obligations/.test(sendSection.textContent), sendSection && sendSection.textContent);
      // Typing in Send to finds a stand-in bot across projects too (`Release captain`, Kestrel).
      type(input(), 'release');
      return until(function () { return rows().some(function (r) { return /Release captain/.test(r.textContent); }); }, 3000, 'stand-in bot found in Send to').then(function () {
        check('typing in Send to finds a stand-in bot with no session', rows().some(function (r) { return /Release captain/.test(r.textContent) && /bot:release/.test(r.textContent); }));
        key(window, { key: 'Escape' });
        return until(function () { return !document.querySelector('.ca-quick-sending'); }, 3000, 'back from Send to');
      });
    })
    .then(function () {
      // 4. ⌘1 calls send_to_bot with the prompt.
      key(window, { key: '1', code: 'Digit1', metaKey: true });
      return until(function () { return sent('send_to_bot').length > 0; }, 5000, 'send_to_bot called');
    })
    .then(function () {
      var call = sent('send_to_bot')[0];
      check('⌘1 hands it to the bot, and nothing starts', sent('start_from_quick').length === 0);
      check('through send_to_bot', call && call.id === 'b-sec' && call.text === PROMPT, JSON.stringify(call));
      done();
    })
    .catch(function (e) { check('ran', false, String(e)); done(); });
})();
