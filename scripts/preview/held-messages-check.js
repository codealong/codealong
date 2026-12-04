// Checks messages held in Codealong's outbox (`Pending.held`) shown on a pending question card
// (HeldMessages.tsx): the held message appears with its sender, preview text, "Use as answer",
// and Discard; Discard removes one without closing the question; "Use as answer" calls
// `session_use_held` with the pending id and held id; and many held messages scroll inside
// `.ca-held` without pushing the card's footer actions out of view.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/held-messages-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var picked = null;
  var dense = null;
  var pending = {
    id: 'ask-held-1',
    label: 'Asks you · Rollout plan',
    input: null,
    cannot: null,
    questions: [
      {
        question: 'Northwind release 2.4: do we start with a 10% canary window, or cut over all regions now?',
        header: 'Rollout plan',
        options: [
          { label: 'Canary first (Recommended)', description: 'Deploy to staging and 10% of traffic before full rollout.' },
          { label: 'All regions now', description: 'Skip the canary window and deploy everywhere at once.' },
        ],
      },
    ],
    held: [
      {
        id: 'h-1',
        from: 'Release helper',
        text: 'Use the **canary rollout** first, and keep full cutover gated on error rates staying flat for 15 minutes.',
        at: Date.now() - 120e3,
      },
      {
        id: 'h-2',
        from: 'Metrics check',
        text: 'Staging p99 latency is 42ms after the migration, well within the 80ms budget.',
        at: Date.now() - 45e3,
      },
    ],
  };
  var manyHeld = [];
  for (var i = 1; i <= 12; i++) {
    manyHeld.push({
      id: 'hm-' + i,
      from: 'Helper ' + i,
      text: 'Status update #' + i + ': staging check passed and build artifacts are ready for review.',
      at: Date.now() - i * 30e3,
    });
  }
  var densePending = {
    id: 'ask-dense-1',
    label: 'Bash · `npm test`',
    input: 'npm test',
    cannot: null,
    held: manyHeld,
  };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var key = (args || {}).key;
    var mine = picked && key === picked.key;
    var isDense = dense && key === dense.key;
    if (cmd === 'session_pending' && mine) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(pending);
    }
    if (cmd === 'session_pending' && isDense) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(densePending);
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
          if (l.hidden || s.visitor || s.archived) return;
          if (!picked) {
            s.status = 'needs';
            s.need = 'question';
            s.statusSince = Date.now() - 180e3;
            s.asks = false;
            s.hosted = false;
            s.heldStamp = pending.held.length + ':aaaa';
            s.excerpt = pending.label;
            picked = { key: s.key, lane: l.id };
          } else if (!dense) {
            s.status = 'needs';
            s.need = 'approval';
            s.statusSince = Date.now() - 90e3;
            s.asks = false;
            s.hosted = false;
            s.heldStamp = densePending.held.length + ':bbbb';
            s.excerpt = densePending.label;
            dense = { key: s.key, lane: l.id };
          }
        });
      });
      return board;
    });
  };

  var rowOf = function (target) { return target && document.getElementById('row-' + target.lane + '::' + target.key); };
  var box = function () { return document.querySelector('.ca-sessinsp .ca-composer.is-questions'); };
  var approvalBox = function () { return document.querySelector('.ca-sessinsp .ca-composer.is-approval'); };
  var items = function () { return Array.prototype.slice.call(box().querySelectorAll('.ca-held-item')); };
  var useBtn = function (item) {
    return Array.prototype.filter.call(item.querySelectorAll('button'), function (b) { return b.textContent.trim().indexOf('Use as answer') >= 0; })[0];
  };

  var isInit = !!(document.currentScript && /\/init\.js(\?|$)/.test(document.currentScript.src));
  say('held-messages check: waiting for the list');
  until(function () { return rowOf(picked); }, 20000)
    .then(function () {
      var r = rowOf(picked);
      r.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      r.click();
      return until(function () { return box() && items().length === 2; }, 5000);
    })
    .then(function () {
      var list = items();
      check('renders both held messages', list.length === 2, 'got ' + list.length);
      check('shows sender and text', /Held from Release helper/.test(list[0].textContent) && /canary rollout/.test(list[0].textContent), list[0].textContent);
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
          // Switch to the approval card with 12 held messages and verify the strip scrolls
          // without pushing the Allow/Deny footer out of the viewport.
          check('fixture found a second session for dense held-messages layout check', !!dense);
          if (!dense) return;
          return until(function () { return rowOf(dense); }, 5000).then(function () {
            var r2 = rowOf(dense);
            r2.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
            r2.click();
            return until(function () {
              var ab = approvalBox();
              return ab && ab.querySelectorAll('.ca-held-item').length === 12;
            }, 5000);
          }).then(function () {
            var ab = approvalBox();
            var strip = ab.querySelector('.ca-held');
            var foot = ab.querySelector('.ca-composer-foot');
            var fr = foot.getBoundingClientRect();
            check('dense held strip scrolls inside max-height', strip.scrollHeight > strip.clientHeight, strip.scrollHeight + ' <= ' + strip.clientHeight);
            check('approval footer stays visible inside viewport', fr.bottom <= window.innerHeight + 1 && fr.top >= 0, Math.round(fr.top) + '..' + Math.round(fr.bottom) + ' vs ' + window.innerHeight);
          });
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
