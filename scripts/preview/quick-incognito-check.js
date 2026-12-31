// Checks starting an incognito session from the quick panel (IncognitoBits.tsx, Quick.tsx,
// useQuickActions.ts): the box's hat and glasses are off as it opens; on, the box is dark, Start
// says so and names no bot, and a prompt has nobody else to go to; the start goes with `incognito`
// and under no bot; and it's for that one start, off again for the next.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-incognito-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'Northwind');
  localStorage.removeItem('codealong.quick.archived');
  var PROMPT = 'Work out what my savings come to';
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
  var toggle = function () { return document.querySelector('.ca-quick-incognito'); };
  var on = function () { return toggle().getAttribute('aria-pressed') === 'true'; };
  var under = function () { return document.querySelector('.ca-quick-startmore'); };
  var ground = function () { var c = getComputedStyle(document.querySelector('.ca-quick-box')).backgroundColor.match(/\d+/g).map(Number); return c[0] + c[1] + c[2]; };
  var light;
  var start = function (n) {
    type(input(), PROMPT);
    return until(function () { return input().value === PROMPT; }, 3000, 'what is typed')
      .then(function () {
        key(input(), { key: 'Enter', code: 'Enter', metaKey: true });
        return until(function () { return sent('start_from_quick').length === n; }, 5000, 'start ' + n);
      })
      .then(function () { return sent('start_from_quick')[n - 1].spec; });
  };

  say('quick incognito check: waiting for the quick panel');
  until(function () { return !!input() && !!toggle() && !!under(); }, 20000, 'the toggle, and Start under the bot')
    .then(function () {
      check('it opens off, by its icon alone', !on() && toggle().textContent === '' && toggle().getAttribute('aria-label') === 'Incognito', toggle().outerHTML);
      light = ground();
      toggle().click();
      return until(on, 3000, 'incognito on');
    })
    .then(function () {
      check('on, Start says so, and names no bot', /^Start incognito/.test(quickBox.start().textContent) && !under(), quickBox.start().textContent);
      check('and the whole box is dark', light > 700 && ground() < 120, light + ' → ' + ground());
      check('the prompt keeps the keyboard', document.activeElement === input(), document.activeElement && document.activeElement.className);
      type(input(), PROMPT);
      return wait(300);
    })
    .then(function () {
      check('a prompt has nobody else to go to, and the line under the box says why', all('.ca-quick-list .ca-quick-row').length === 0 && /no one else to send it to/.test(quickBox.said()), quickBox.said());
      return start(1);
    })
    .then(function (spec) {
      check('the start is incognito, and nobody’s helper', spec.incognito === true && !spec.from && !spec.helper && spec.prompt === PROMPT, JSON.stringify(spec));
      return until(function () { return !on(); }, 3000, 'incognito off again');
    })
    .then(function () { return start(2); })
    .then(function (spec) {
      check('the next start isn’t', !spec.incognito && spec.from === 'bot:b-sec', JSON.stringify(spec));
      done();
    })
    .catch(function (e) { check('ran to the end', false, String(e)); done(); });
})();
