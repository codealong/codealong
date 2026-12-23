// Checks finding a model in the quick panel's agent menu (⌘L) by what you'd call it (Picker.tsx,
// find.ts, modelLines.ts): each account's models are a line each, its default's said on its own
// line; a version finds the harness's name for it (`claude 5.5` is Opus 5.5, the best match on
// top for ⏎), a slip still finds it, and words nothing has say so; a model that comes in levels
// is one line, whose level is a step of the effort row, or found by its name. The lines fit the
// menu with none cut off sideways, and it opens with the one picked in view.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/agent-menu-check.js
// On real data it needs nothing by name: what it looks for is the made-up Mac's, noted if missing.
(function () {
  var agentChip = function () { return q('.ca-quick-agent .ca-quick-chip'); };
  var filter = function () { return q('.ca-quick-agent .ca-picker-filter'); };
  var list = function () { return q('.ca-quick-agent .ca-picker-list'); };
  var titleOf = function (o) { return q('.ca-picker-title', o).textContent; };
  var titles = function () { return all('.ca-quick-agent .ca-picker-opt').map(titleOf); };
  var on = function () { var o = q('.ca-quick-agent .ca-picker-opt.is-on'); return o ? titleOf(o) : null; };
  var section = function (name) { return all('.ca-quick-agent .ca-picker-section').filter(function (s) { var n = q('.ca-quick-acct-name', s); return !!n && n.textContent === name; })[0]; };
  var open = function () {
    key(window, { key: 'l', metaKey: true });
    return until(function () { return !!filter(); }, 3000, 'the agent menu');
  };
  var find = function (words) { type(filter(), words); return wait(100); };
  var enter = function () {
    key(filter(), { key: 'Enter' });
    return until(function () { return !filter(); }, 2000, 'the menu put away');
  };

  localStorage.setItem('codealong.quick.project', 'All projects');
  say('agent menu check: waiting for the panel');
  until(function () { return calls('quick_ready').length > 0 && !!agentChip() && !agentChip().disabled; }, 30000, 'the panel')
    .then(open)
    .then(function () {
      check('no line runs past the menu’s side', list().scrollWidth <= list().clientWidth, list().scrollWidth + ' in ' + list().clientWidth);
      var tall = all('.ca-quick-agent .ca-picker-opt').filter(function (o) { return o.getBoundingClientRect().height > 30; });
      check('each is one line', tall.length === 0, tall.map(titleOf).join(', '));
      var google = section('antigravity');
      if (!google || titles().indexOf('Opus 5.5') < 0) return note('not the made-up Mac: the rest is skipped');
      var claude = section('claude');
      check('an account’s default is said on its model’s line, once', all('.ca-picker-title', claude).map(function (t) { return t.textContent; }).join() === 'Fable 5.1,Opus 5.5,Sonnet 5.5,Haiku 4.5' && q('.ca-picker-detail', claude).textContent === 'Default', claude.textContent);
      check('a model that comes in levels is one line', all('.ca-picker-title', google).map(function (t) { return t.textContent; }).join() === 'Gemini 3 Pro,Gemini 3 Flash', google.textContent);
      return find('claude 5.5')
        .then(function () {
          check('a version finds the model under its harness’s name', on() === 'Opus 5.5' && titles().every(function (t) { return /5\.5/.test(t); }), titles().join(', '));
          return find('sonet');
        })
        .then(function () {
          check('a slip still finds it', on() === 'Sonnet 5.5' && titles().every(function (t) { return t === 'Sonnet 5.5'; }), titles().join(', '));
          return find('gemini low');
        })
        .then(function () {
          check('a level typed brings out the model at it', titles().join() === 'Gemini 3 Pro (Low)', titles().join(', '));
          return enter();
        })
        .then(function () {
          check('⏎ picks the best match', /Gemini 3 Pro \(Low\)/.test(agentChip().textContent), agentChip().textContent);
          return open();
        })
        .then(function () {
          var o = q('.ca-quick-agent .ca-picker-opt.is-on').getBoundingClientRect();
          var l = list().getBoundingClientRect();
          check('it opens with the one picked in view', on() === 'Gemini 3 Pro' && o.top >= l.top && o.bottom <= l.bottom && document.scrollingElement.scrollTop === 0, JSON.stringify([on(), o.top, o.bottom, l.top, l.bottom]));
          var steps = all('.ca-quick-agent .ca-effort-step');
          check('its levels are the effort row’s steps, at the one picked', steps.map(function (b) { return b.textContent; }).join() === 'Low,High' && q('.ca-effort-said').textContent === 'Low', q('.ca-effort').textContent);
          key(filter(), { key: 'ArrowRight' });
          return until(function () { return /Gemini 3 Pro \(High\)/.test(agentChip().textContent); }, 2000, '→ to its next level: ' + agentChip().textContent);
        })
        .then(function () {
          check('→ goes to the next, and the menu stays', !!filter() && q('.ca-effort-said').textContent === 'High', '');
          check('with the line it’s on still the one ⏎ picks', on() === 'Gemini 3 Pro', on());
          return enter();
        })
        .then(function () {
          check('so ⏎ keeps the account and its level', /antigravity/.test(agentChip().textContent) && /Gemini 3 Pro \(High\)/.test(agentChip().textContent), agentChip().textContent);
          return open();
        })
        .then(function () { return find('zzqx'); })
        .then(function () {
          check('words nothing has say so', /Nothing matches/.test(list().textContent), list().textContent);
        });
    })
    .then(done, stopped);
})();
