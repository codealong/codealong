// Checks that Auto and routing groups keep showing what they will pick (account and model) on the
// quick panel's single-line foot even with linked machines and voice on (QuickBar.tsx, Quick.css):
// first "This machine" collapses to its desktop icon, then effort drops, then repo/worktree/machine
// names trim, then the picked account prefix hides while the model stays visible, and last the
// agent chip itself trims with an ellipsis rather than hiding the model completely.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_VOICE=1 scripts/preview.sh quick '' scripts/preview/quick-auto-model-check.js
(function () {
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'start_options') return p;
    return p.then(function (o) {
      var list = o.accounts || [];
      var can = list.filter(function (a) { return a.places && a.places.length > 0; });
      var first = list.find(function (a) { return a.name === 'antigravity' && a.places && a.places.length > 0; }) || can[0];
      var second = list.find(function (a) { return a.name === 'claude2' && a.places && a.places.length > 0; }) || can[1] || first;
      var accounts = list.map(function (a) {
        if (first && a.name === first.name) {
          return Object.assign({}, a, {
            defaultModel: 'gemini-4-neon-xhigh',
            models: [{ id: 'gemini-4-neon-xhigh', label: 'Gemini Neon (XHigh)' }].concat(a.models || []),
          });
        }
        if (second && a.name === second.name) {
          return Object.assign({}, a, {
            defaultModel: 'opus[1m]',
            models: [{ id: 'opus[1m]', label: 'Opus 5.6 (1M context)' }].concat(a.models || []),
          });
        }
        return a;
      });
      // Each group's members in order, as the engine ranks a fallback group with room in them all.
      var inOrder = function (g) { return Object.assign({}, g, { picks: g.members.map(function (m) { return { account: m.account, reason: 'first', resetsAt: null }; }) }); };
      var groups = first
        ? [
            { name: 'personal', strategy: 'fallback', members: [{ account: first.name }].concat(second && second.name !== first.name ? [{ account: second.name }] : []) },
            { name: 'authorized-claude', strategy: 'fallback', members: [{ account: (second || first).name }] },
            { name: 'authorized-very-long-routing-group', strategy: 'fallback', members: [{ account: first.name }] },
          ].map(inOrder)
        : o.groups;
      return Object.assign({}, o, { accounts: accounts, groups: groups, autoGroup: first ? 'personal' : o.autoGroup });
    });
  };

  localStorage.setItem('codealong.quick.project', 'All projects');
  var bar = function () { return q('.ca-quick-bar'); };
  var agentChip = function () { return q('.ca-quick-agent .ca-quick-chip'); };
  var agentLabel = function () { var s = q('.ca-quick-agent .ca-quick-chip > span'); return s ? s.textContent : ''; };
  var detail = function () { return q('.ca-quick-agent .ca-quick-chip-detail'); };
  var picked = function () { return q('.ca-quick-agent .ca-quick-chip-picked'); };
  var place = function () { return q('.ca-quick-agent .ca-quick-chip-place'); };
  var machineChip = function () { return all('.ca-quick-bar .ca-quick-chip').filter(function (c) { return /Machine \(⌘D\)/.test(c.title); })[0]; };
  var filter = function () { return q('.ca-picker-filter'); };
  var visible = function (el) {
    if (!el) return false;
    var s = getComputedStyle(el);
    var r = el.getBoundingClientRect();
    return s.display !== 'none' && s.visibility !== 'hidden' && r.width > 2 && r.height > 2;
  };
  var fitsOneLine = function () {
    var b = bar();
    var r = b.getBoundingClientRect();
    return b.scrollWidth <= b.clientWidth + 1 && r.height <= 40;
  };
  var pickAgent = function (name) {
    key(window, { key: 'l', code: 'KeyL', metaKey: true });
    return until(function () { return !!filter(); }, 3000, 'agent menu')
      .then(function () {
        type(filter(), name);
        return until(function () {
          var on = q('.ca-quick-agent .ca-picker-opt.is-on .ca-picker-title');
          return !!on && on.textContent === name;
        }, 3000, 'matching option ' + name);
      })
      .then(function () {
        key(filter(), { key: 'Enter', code: 'Enter' });
        return until(function () { return !filter() && agentLabel() === name && fitsOneLine(); }, 3000, 'agent chip showing ' + name);
      });
  };

  say('quick auto model check: waiting for the panel');
  until(function () { return calls('quick_ready').length > 0 && !!agentChip() && !agentChip().disabled && !!machineChip() && !!detail() && typeof bar().dataset.tight === 'string' && fitsOneLine(); }, 30000, 'the quick bar')
    .then(function () {
      var d = detail();
      var p = picked();
      var dr = d.getBoundingClientRect();
      var mr = machineChip().getBoundingClientRect();
      var tight = bar().dataset.tight;
      note('auto: tight=' + tight + ' chip="' + agentChip().textContent + '" detailW=' + Math.round(dr.width) + ' machineW=' + Math.round(mr.width));
      check('Auto keeps its picked account and model visible', visible(d) && visible(p) && dr.width > 80 && /antigravity/.test(d.textContent) && /Gemini Neon \(XHigh\)/.test(d.textContent), 'tight=' + tight + ' detailW=' + Math.round(dr.width) + ' text=' + d.textContent);
      check('Auto fits on one line without overflowing', fitsOneLine(), bar().scrollWidth + ' in ' + bar().clientWidth);
      check('This machine collapses to its icon when tight while keeping its label', (tight === '0' || mr.width <= 32) && machineChip().textContent === 'This machine', 'tight=' + tight + ' machineW=' + Math.round(mr.width));
      return pickAgent('authorized-claude');
    })
    .then(function () {
      var d = detail();
      var dr = d.getBoundingClientRect();
      var tight = bar().dataset.tight;
      note('group: tight=' + tight + ' chip="' + agentChip().textContent + '" detailW=' + Math.round(dr.width));
      check('a routing group keeps what it will pick visible', visible(d) && dr.width > 40 && /Opus 5\.6 1M/.test(d.textContent), 'tight=' + tight + ' detailW=' + Math.round(dr.width) + ' text=' + d.textContent);
      check('and still fits on one line', fitsOneLine(), bar().scrollWidth + ' in ' + bar().clientWidth);
      return pickAgent('authorized-very-long-routing-group');
    })
    .then(function () {
      // Switch to a non-default place (Background) so the bar is at its most crowded.
      key(window, { key: 'o', code: 'KeyO', metaKey: true });
      return until(function () { return all('.ca-picker-foot [role="radio"]').length > 1; }, 3000, 'Runs in row')
        .then(function () {
          var bg = all('.ca-picker-foot [role="radio"]').filter(function (b) { return b.textContent === 'Background'; })[0];
          if (!bg) throw new Error('Background option missing in Runs in row');
          bg.click();
          key(window, { key: 'Escape', code: 'Escape' });
          return until(function () { return !filter() && !!place() && /Background/.test(place().textContent) && fitsOneLine(); }, 3000, 'Background place on agent chip');
        });
    })
    .then(function () {
      var d = detail();
      var dr = d.getBoundingClientRect();
      var modelNode = Array.prototype.slice.call(d.childNodes).filter(function (n) { return n.nodeType === 3 && n.textContent.trim(); }).pop();
      if (!modelNode) throw new Error('Model text node missing in agent chip detail');
      var range = document.createRange();
      range.selectNodeContents(modelNode);
      var textW = range.getBoundingClientRect().width;
      var tight = bar().dataset.tight;
      note('crowded: tight=' + tight + ' chip="' + agentChip().textContent + '" detailW=' + dr.width.toFixed(3) + ' textW=' + textW.toFixed(3));
      check('even at its tightest, the model stays whole and visible on one line', visible(d) && textW <= dr.width && /Gemini Neon \(XHigh\)/.test(modelNode.textContent) && fitsOneLine(), 'tight=' + tight + ' textW=' + textW.toFixed(3) + ' detailW=' + dr.width.toFixed(3) + ' bar=' + bar().scrollWidth + '/' + bar().clientWidth);
    })
    .then(done)
    .catch(stopped);
})();
