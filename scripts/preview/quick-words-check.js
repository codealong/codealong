// Checks what the quick panel says of what ⏎ would do (start.ts, route.ts, quick.ts): Start's
// tooltip, the agent chip and the worktree chip, Jev's suggestions for a prompt (their names,
// lines, places and tooltips), and the agent menu's lines. It notes every one of
// them, so two builds run on one snapshot can be told apart by their notes.
// @fixture-run: PREVIEW_ROUTE=scripts/preview/route-sample.json PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-words-check.js
// @fixture-run: PREVIEW_ROUTE=scripts/preview/route-start-sample.json PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-words-check.js
// @fixture-run: PREVIEW_ROUTE=scripts/preview/route-find-sample.json PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-words-check.js
(function () {
  var text = function (sel, root) { var el = q(sel, root); return el ? el.textContent : null; };
  var agentChip = function () { return q('.ca-quick-agent .ca-quick-chip'); };
  // Jev's answer, not what stands in for it while Jev works.
  var suggestions = function () { return all('.ca-quick-row.is-suggest:not(.is-note):not(.is-stale)'); };
  var box = function () { return q('.ca-quick-input textarea'); };

  localStorage.setItem('codealong.quick.project', 'All projects');
  say('quick words check: waiting for the panel');
  until(function () { return calls('quick_ready').length > 0 && !!agentChip() && !agentChip().disabled && !!quickBox.start(); }, 30000)
    .then(function () {
      check('Start says where it starts, what it does and its key', /^Start .+ · .+\n.+\.\n.*⌘⏎ starts it$/.test(quickBox.does()), quickBox.does());
      note('start: ' + quickBox.does().replace(/\n/g, ' / '));
      note('agent chip: ' + agentChip().textContent);
      var tree = all('.ca-quick-chip').filter(function (b) { return /Worktree \(⌘B\)/.test(b.title); })[0];
      note('worktree: ' + (tree ? tree.textContent + ' / ' + tree.title.replace(/\n/g, ' / ') : 'none'));
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box(), 'Fix the login page so it remembers the account');
      box().dispatchEvent(new Event('input', { bubbles: true }));
      return until(function () { return suggestions().length > 0; }, 10000);
    })
    .then(function () {
      check('Jev’s suggestions are listed', suggestions().length > 0, String(suggestions().length));
      suggestions().forEach(function (r, i) {
        note('suggestion ' + (i + 1) + ': ' + text('.ca-quick-row-title', r) + ' | ' + text('.ca-quick-row-why', r) + ' | ' + text('.ca-quick-row-where', r) + ' | ' + r.title.replace(/\n/g, ' / '));
      });
      note('start with a prompt: ' + quickBox.does().replace(/\n/g, ' / '));
      check('and ⏎ is Start’s, however likely one is', quickBox.lit() && !suggestions().some(function (r) { return r.classList.contains('is-active'); }), quickBox.does());
      var lines = all('.ca-quick-list .ca-quick-row').filter(function (r) { return r.getBoundingClientRect().height > 34; });
      check('each row is one line', lines.length === 0, lines.map(function (r) { return r.textContent; }).join(' | '));
      key(window, { key: 'l', metaKey: true });
      return until(function () { return all('.ca-picker-opt').length > 0; }, 3000);
    })
    .then(function () {
      var lines = all('.ca-picker-opt').map(function (o) { return o.textContent; });
      check('the agent menu lists its lines', lines.length > 0, String(lines.length));
      note('agent menu: ' + lines.join(' | '));
      var heads = all('.ca-quick-acct').map(function (h) { return h.textContent; });
      note('accounts: ' + heads.join(' | '));
      var foot = q('.ca-picker-foot-note');
      note('effort: ' + (foot ? foot.textContent : 'none'));
    })
    .then(done)
    .catch(stopped);
})();
