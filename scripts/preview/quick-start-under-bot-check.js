// Checks starting a new session under a project's default bot on ⌘⏎ (`Start in <repo>, under
// <Bot>`) and toggling `On its own` in the quick panel's bottom bar (Quick.tsx, QuickBits.tsx,
// QuickBar.tsx, useQuickActions.ts).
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
  var startRow = function () { return document.querySelector('.ca-quick-compose'); };
  var underChip = function () { return document.querySelector('.ca-quick-under-chip'); };
  var cmdEnter = function () { key(input(), { key: 'Enter', code: 'Enter', metaKey: true }); };

  say('quick start-under-bot check: waiting for quick panel');
  until(function () { return !!input() && !!startRow() && !!underChip(); }, 20000, 'start row and under-bot chip')
    .then(function () { return wait(250); })
    .then(function () {
      var sr = startRow().textContent;
      check('start row shows ", under <Bot>" and report-back subtitle', /,\s*under\b/.test(sr) && /Security obligations/.test(sr) && /Reports back to Security obligations\./.test(sr), sr);
      check('bottom bar shows active "Under <Bot>" toggle chip', /Under Security obligations/.test(underChip().textContent) && underChip().getAttribute('aria-pressed') === 'true', underChip().textContent);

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

      // 2. Clicking the toggle chip switches to "On its own" and removes ", under <Bot>".
      underChip().click();
      return until(function () { return /On its own/.test(underChip().textContent); }, 3000, 'On its own chip');
    })
    .then(function () {
      var sr = startRow().textContent;
      check('toggling On its own clears ", under <Bot>" from start row', !/,\s*under\s*Security obligations/.test(sr) && !/Reports back to Security obligations/.test(sr) && underChip().getAttribute('aria-pressed') === 'false', sr);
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
      done();
    })
    .catch(function (e) { check('ran', false, String(e)); done(); });
})();
