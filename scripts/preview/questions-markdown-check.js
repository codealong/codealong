// Checks how a question's words and its choices are drawn in the box that answers them
// (QuestionList.tsx): the question as Markdown, its paragraphs and list kept and its link one
// that opens, its first paragraph in the question's weight and the rest lighter; a choice's
// description with its marks but no link, since the choice is a button; and a choice's preview
// under it, outside its button, in monospace with its lines and spacing as written.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/questions-markdown-check.js
// As PREVIEW_INIT (with PREVIEW_NAME=questions-markdown) it leaves the panel open on the question
// for a screenshot: it picks nothing.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var picked = null;
  var grid = '┌────────┬────────┐\n│ Theme  │ Keys   │\n├────────┼────────┤\n│ Light  │ ⌘K     │\n└────────┴────────┘';
  var list = '┌─────────────────┐\n│ Theme      Light│\n│ Keys          ⌘K│\n└─────────────────┘';
  var pending = {
    id: 'ask-md',
    label: 'Asks you · Which layout should the settings page use?',
    input: null,
    cannot: null,
    questions: [
      {
        question: 'Which layout should the **settings** page use?\n\nBoth keep every setting on one page. It covers:\n- the theme and its accent\n- the keys and what they do\n\nMock of each: https://example.com/northwind/mocks',
        header: 'Layout',
        options: [
          { label: 'Grid', description: 'Two **columns**, as `settings.tsx` lays out today; see https://example.com/northwind/grid', preview: grid },
          { label: 'List', description: 'One column, each setting on a row of its own', preview: list },
        ],
      },
    ],
  };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_pending' && picked && (args || {}).key === picked.key) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(pending);
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          if (picked || l.hidden || s.visitor || s.archived) return;
          s.status = 'needs';
          s.statusSince = Date.now() - 60e3;
          s.asks = false;
          s.hosted = false;
          s.excerpt = pending.label;
          picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var box = function () { return document.querySelector('.ca-sessinsp .ca-composer.is-questions'); };
  var weight = function (el) { return Number(getComputedStyle(el).fontWeight); };

  say('questions markdown check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return box() && box().querySelector('.ca-question-text'); }, 5000);
    })
    .then(function () {
      var text = box().querySelector('.ca-question-text');
      var paras = text.querySelectorAll(':scope > p');
      check('the question in paragraphs, with its list', paras.length === 3 && text.querySelectorAll('li').length === 2, text.innerHTML.slice(0, 200));
      check('its first paragraph strong, the rest lighter', weight(paras[0]) > weight(paras[1]), weight(paras[0]) + ' vs ' + weight(paras[1]));
      var link = text.querySelector('a.ca-md-a');
      check('its link opens', !!link && link.getAttribute('href') === 'https://example.com/northwind/mocks', link ? link.outerHTML : 'no link');
      var choices = box().querySelectorAll('button.ca-question-choice');
      var desc = choices[0].querySelector('.ca-question-desc');
      check('a description keeps its marks', !!desc.querySelector('strong') && !!desc.querySelector('code'), desc.innerHTML);
      check('but no link inside its button', !choices[0].querySelector('a'), desc.innerHTML);
      var previews = box().querySelectorAll('pre.ca-question-preview');
      check('a preview under each choice, outside its button', previews.length === 2 && choices[0].nextElementSibling === previews[0] && choices[1].nextElementSibling === previews[1], previews.length + ' previews');
      check('drawn as written', previews[0].textContent === grid && getComputedStyle(previews[0]).whiteSpace === 'pre-wrap', JSON.stringify(previews[0].textContent));
      check('in monospace', /mono/i.test(getComputedStyle(previews[0]).fontFamily), getComputedStyle(previews[0]).fontFamily);
      // The box with drawn lines fits its preview: a mockup's lines don't wrap in a wide panel.
      check('a mockup’s lines stay whole', previews[0].scrollWidth <= previews[0].clientWidth + 1 && previews[0].getBoundingClientRect().height < 140, previews[0].scrollWidth + ' / ' + previews[0].clientWidth + ', ' + previews[0].getBoundingClientRect().height + 'px');
      previews[1].click();
      check('a click on a preview picks nothing', choices[1].getAttribute('aria-checked') === 'false');
    })
    .then(done)
    .catch(stopped);
})();
