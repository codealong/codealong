// Checks messages held in Codealong's outbox (`Pending.held`) shown on a pending question card
// (HeldMessages.tsx): the held message appears with its sender, preview text, "Use as answer",
// and Discard; Discard removes one without closing the question; and "Use as answer" calls
// `session_use_held` with the pending id and held id.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/held-messages-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var picked = null;
  var pending = {
    id: 'ask-held-1',
    label: 'Asks you · Phones, DLP',
    input: null,
    cannot: null,
    questions: [
      {
        question: 'Mortenson items 11 and 12: do we commit to a Workspace upgrade, or give the rationale?',
        header: 'Phones, DLP',
        options: [
          { label: 'Rationale only (Recommended)', description: 'State the controls above and say it is by design for now.' },
          { label: 'Commit to the upgrade', description: 'Check per-seat pricing first, then commit by a date.' },
        ],
      },
    ],
    held: [
      {
        id: 'h-1',
        from: 'Security review',
        text: 'Use the **by-design rationale** for items 11 and 12, and keep Business Plus work profiles as an internal fallback.',
        at: Date.now() - 120e3,
      },
      {
        id: 'h-2',
        from: 'Pricing lookup',
        text: 'Google Workspace Enterprise Standard is listed at $27/seat/mo on annual terms.',
        at: Date.now() - 45e3,
      },
    ],
  };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var mine = picked && (args || {}).key === picked.key;
    if (cmd === 'session_pending' && mine) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(pending);
    }
    if (cmd === 'session_discard_held' && mine) {
      window.__calls.push([cmd, args, options]);
      pending = Object.assign({}, pending, { held: pending.held.filter(function (m) { return m.id !== args.id; }) });
      return Promise.resolve('Discarded the held message.');
    }
    if (cmd === 'session_use_held' && mine) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve('Answered with the held message.');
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
          s.need = 'question';
          s.statusSince = Date.now() - 180e3;
          s.asks = false;
          s.hosted = false;
          s.heldMessages = pending.held.length;
          s.excerpt = pending.label;
          picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var box = function () { return document.querySelector('.ca-sessinsp .ca-composer.is-questions'); };
  var items = function () { return Array.prototype.slice.call(box().querySelectorAll('.ca-held-item')); };
  var useBtn = function (item) {
    return Array.prototype.filter.call(item.querySelectorAll('button'), function (b) { return b.textContent.trim().indexOf('Use as answer') >= 0; })[0];
  };

  var isInit = !!(document.currentScript && /\/init\.js(\?|$)/.test(document.currentScript.src));
  say('held-messages check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return box() && items().length === 2; }, 5000);
    })
    .then(function () {
      var list = items();
      check('renders both held messages', list.length === 2, 'got ' + list.length);
      check('shows sender and text', /Held from Security review/.test(list[0].textContent) && /by-design rationale/.test(list[0].textContent), list[0].textContent);
      check('offers Use as answer and Discard', !!useBtn(list[0]) && !!list[0].querySelector('.ca-held-discard'));
      var br = box().getBoundingClientRect();
      var ir = list[0].getBoundingClientRect();
      check('held item stays inside the question card', ir.left >= br.left && ir.right <= br.right + 1, Math.round(ir.right) + ' vs ' + Math.round(br.right));
      // When loaded as PREVIEW_INIT for screenshots, leave both held messages visible.
      if (isInit) return;
      // Discard the second held message and verify the question stays open with only the first.
      list[1].querySelector('.ca-held-discard').click();
      return until(function () { return items().length === 1; }, 3000)
        .then(function () {
          var discarded = calls('session_discard_held');
          check('discard calls session_discard_held', discarded.length === 1 && discarded[0][1].id === 'h-2', JSON.stringify(discarded));
          check('question remains open after discard', !!box());
          // Use the remaining held message as the answer.
          useBtn(items()[0]).click();
          return until(function () { return calls('session_use_held').length === 1; }, 3000);
        })
        .then(function () {
          var used = calls('session_use_held')[0][1];
          check('Use as answer calls session_use_held with both ids', used.pendingId === 'ask-held-1' && used.heldId === 'h-1', JSON.stringify(used));
        });
    })
    .then(function () {
      if (!isInit) done();
    })
    .catch(function (e) {
      check('completed without error', false, String(e));
      done();
    });
})();
