// Checks who a prompt is offered to in the quick panel before anyone's asked (quickBots.ts
// `offeredBots`): the project's default bot, then the ones you write to most, each with what it
// answers on, there while Jev is still working out the rest. Start only starts a session of its
// own, which reports to nobody; while ⏎ is a bot's row the box's settings, which aren't the bot's,
// stand back; and a bot's row sends it what's typed.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-bots-offered-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'All projects');
  localStorage.removeItem('codealong.quick.archived');
  var PROMPT = 'Add a retry button to the webhook details panel';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'search_text') return Promise.resolve({ hits: [], building: false, off: false });
    if (cmd === 'route_quick') return new Promise(function () {});
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.decisions = Object.assign({}, board.decisions, { quick_panel: true });
      board.projects = (board.projects || []).map(function (proj) {
        return proj.name === 'Northwind' ? Object.assign({}, proj, { defaultBot: 'b-sec' }) : proj;
      });
      // The release captain is written to; the default bot never was.
      board.bots = board.bots.map(function (b) { return b.id === 'b-rel' ? Object.assign({}, b, { wrote: { at: Date.now() - 3600e3, times: 4 } }) : b; });
      return board;
    });
  };

  var input = function () { return document.querySelector('.ca-quick-input textarea'); };
  var bots = function () { return all('.ca-quick-list [data-row^="bot-handoff:"]'); };
  var titles = function () { return bots().map(function (r) { return q('.ca-quick-row-title', r).textContent; }); };
  var aside = function () { return !!q('.ca-quick-bar.is-aside'); };

  say('quick bots offered check: waiting for the quick panel');
  until(function () { return !!input() && !!quickBox.start() && calls('quick_ready').length > 0; }, 20000, 'the panel')
    .then(function () {
      type(input(), PROMPT);
      return until(function () { return bots().length > 0; }, 3000, 'a bot under the box');
    })
    .then(function () {
      check('in all projects it’s offered to the bots you write to', titles().join() === 'Release captain', titles().join());
      key(window, { key: '1', code: 'Digit1', metaKey: true, altKey: true });
      return until(function () { return quickBox.project() === 'Northwind'; }, 3000, 'Northwind');
    })
    .then(function () { return until(function () { return titles()[0] === 'Security obligations'; }, 3000, 'the project’s bot'); })
    .then(function () {
      check('in a project to its default bot, and not another project’s', titles().join() === 'Security obligations', titles().join());
      var where = q('.ca-quick-row-where', bots()[0]);
      check('with what it answers on', !!where && /^claude/.test(where.textContent), where && where.textContent);
      check('⏎ is Start’s, which is a session of its own', quickBox.lit() && /^Start/.test(quickBox.start().textContent) && !/under/i.test(quickBox.start().textContent) && !aside(), quickBox.start().textContent);
      key(input(), { key: 'Enter', code: 'Enter' });
      return until(function () { return sent('start_from_quick').length === 1; }, 5000, 'the start');
    })
    .then(function () {
      var spec = sent('start_from_quick')[0].spec;
      check('it reports to nobody', !spec.from && !spec.helper && !spec.report && spec.prompt === PROMPT, JSON.stringify(spec));
      type(input(), PROMPT);
      return until(function () { return bots().length > 0; }, 3000, 'the bot again');
    })
    .then(function () {
      key(input(), { key: 'ArrowDown' });
      return until(function () { return aside() && bots()[0].getAttribute('aria-selected') === 'true'; }, 3000, 'the bot’s row');
    })
    .then(function () {
      check('with ⏎ on the bot’s row, the box’s settings stand back and Start keeps ⌘⏎', aside() && !quickBox.lit() && bots()[0].getAttribute('aria-selected') === 'true', q('.ca-quick-bar').className);
      key(input(), { key: 'Enter', code: 'Enter' });
      return until(function () { return sent('send_to_bot').length === 1; }, 5000, 'the send');
    })
    .then(function () {
      check('⏎ sends it to the bot', sent('send_to_bot')[0].id === 'b-sec' && sent('send_to_bot')[0].text === PROMPT, JSON.stringify(sent('send_to_bot')[0]));
    })
    .then(done, stopped);
})();
