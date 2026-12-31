// Checks starting a new session under a project's default bot (Start under, with its face) and the
// caret beside Start that has it start on its own (QuickStart.tsx, useQuickActions.ts).
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-start-under-bot-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'Northwind');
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
      return board;
    });
  };

  var input = function () { return document.querySelector('.ca-quick-input textarea'); };
  var more = function () { return document.querySelector('.ca-quick-startmore'); };
  var under = function () { return quickBox.start().getAttribute('aria-label') === 'Start under Security obligations'; };
  // Opens the caret's menu and picks the line that starts so.
  var how = function (words) {
    more().click();
    return until(function () { return all('.ca-quick-startmenu button').filter(function (b) { return q('.ca-menu-label', b).textContent.indexOf(words) === 0; })[0]; }, 3000, words + ' in the menu').then(function (line) { line.click(); return wait(50); });
  };
  var cmdEnter = function () { key(input(), { key: 'Enter', code: 'Enter', metaKey: true }); };

  say('quick start-under-bot check: waiting for quick panel');
  until(function () { return !!input() && !!quickBox.start() && !!more(); }, 20000, 'Start and its caret')
    .then(function () { return wait(250); })
    .then(function () {
      check('Start says it’s under the bot, with its face', under() && /^Start under/.test(quickBox.start().textContent) && !!q('.ca-emblem', quickBox.start()), quickBox.start().outerHTML.slice(0, 300));
      check('and that it reports back', /Reports back to Security obligations\./.test(quickBox.does()), quickBox.does());

      // 1. Pressing ⌘⏎ sends start_from_quick with from="bot:b-sec", helper=true, report=true.
      type(input(), PROMPT);
      return wait(150);
    })
    .then(function () {
      cmdEnter();
      return until(function () { return sent('start_from_quick').length === 1; }, 5000, 'first start_from_quick');
    })
    .then(function () {
      var spec = sent('start_from_quick')[0] && sent('start_from_quick')[0].spec;
      check('⌘⏎ starts under the default bot as a reporting helper', !!spec && spec.from === 'bot:b-sec' && spec.helper === true && spec.report === true && spec.prompt === PROMPT, JSON.stringify(spec));

      // 2. The caret's menu has it start on its own, picked with the keyboard, which is the menu's
      // while it's open: with a prompt typed, the bot's row is right behind it.
      type(input(), PROMPT);
      return wait(150);
    })
    .then(function () {
      more().click();
      return until(function () { return document.activeElement && document.activeElement.getAttribute('role') === 'menuitemradio'; }, 3000, 'the keyboard in the menu');
    })
    .then(function () {
      key(document.activeElement, { key: 'ArrowDown' });
      check('↓ goes to On its own, and the list behind stays as it was', /^On its own/.test(q('.ca-menu-label', document.activeElement).textContent) && !q('.ca-quick-list .is-active'), document.activeElement.textContent);
      key(document.activeElement, { key: 'Enter' });
      return until(function () { return document.activeElement === input(); }, 3000, 'the keyboard back in the box');
    })
    .then(function () {
      check('⏎ picks it, sending and starting nothing', sent('send_to_bot').length === 0 && sent('start_from_quick').length === 1 && input().value === PROMPT, input().value);
    })
    .then(function () {
      check('on its own, Start names no bot, and the menu goes', !under() && !/Reports back/.test(quickBox.does()) && !q('.ca-quick-startmenu') && document.activeElement === input(), quickBox.does());
      type(input(), PROMPT);
      return wait(150);
    })
    .then(function () {
      cmdEnter();
      return until(function () { return sent('start_from_quick').length === 2; }, 5000, 'second start_from_quick');
    })
    .then(function () {
      var spec = sent('start_from_quick')[1] && sent('start_from_quick')[1].spec;
      check('⌘⏎ with On its own starts a standalone session without from/helper/report', !!spec && !spec.from && !spec.helper && !spec.report && spec.prompt === PROMPT, JSON.stringify(spec));

      // 3. Switching back to Under <Bot> across a boundary surfaces the non-blocking boundary note
      // and toggling Allow across work sends allowBoundary=true.
      window.__BOT_BOUNDARY__ = ['work'];
      return how('Under Security obligations').then(function () { return until(function () { return !!document.querySelector('.ca-quick-boundary'); }, 5000, 'quick boundary note'); });
    })
    .then(function () {
      var note = document.querySelector('.ca-quick-boundary');
      check('quick boundary note explains default keep-inside behavior', /in the boundary work/.test(note.textContent) && !note.classList.contains('is-allowed'), note.textContent);
      note.querySelector('button').click();
      return until(function () { return document.querySelector('.ca-quick-boundary.is-allowed'); }, 3000, 'quick boundary allowed');
    })
    .then(function () {
      type(input(), PROMPT);
      return wait(150);
    })
    .then(function () {
      cmdEnter();
      return until(function () { return sent('start_from_quick').length === 3; }, 5000, 'third start_from_quick');
    })
    .then(function () {
      var req = sent('start_from_quick')[2];
      check('⌘⏎ after Allow across work sends allowBoundary=true under the bot', !!req && req.allowBoundary === true && req.spec && req.spec.from === 'bot:b-sec', JSON.stringify(req));
      done();
    })
    .catch(function (e) { check('ran', false, String(e)); done(); });
})();
