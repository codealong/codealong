// Checks Done after turn (SendButton.tsx, SessionReply.tsx, SessionPanel.tsx, InsightBits.tsx,
// menus.ts, slash.ts): ⌥⌘⏎ (Ctrl+Alt+Enter on Linux) sends with doneAfter and moves to the next
// waiting session; the split Send pill's caret opens upward with the platform shortcut and sends
// with doneAfter; on a working session, Done in the strip is a split button whose main half still
// runs Mark as done immediately while the menu and bare /done arm done-after-turn; an armed
// session shows its chip in row and header (clickable to cancel) and `Done · after` on the strip;
// a bounced session shows its amber Not marked done chip in row and header, and `/done <prompt>`
// sends the prompt with doneAfter.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/done-after-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_PLATFORM=linux scripts/preview.sh sessions '' scripts/preview/done-after-check.js
(function () {
  var linux = window.__CODEALONG_PLATFORM__ === 'linux' || /\bLinux\b/.test(navigator.userAgent);
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  localStorage.removeItem('codealong.age');

  var now = Date.now();
  var plan = [
    { name: 'DoneA', status: 'needs', since: now - 3 * 3600e3, asks: true, need: 'reply', stoppable: false },
    { name: 'DoneB', status: 'unread', since: now - 2 * 3600e3, asks: false, stoppable: false },
    { name: 'DoneC', status: 'working', since: now - 10 * 60e3, asks: false, stoppable: true },
    {
      name: 'DoneD',
      status: 'working',
      since: now - 5 * 60e3,
      asks: false,
      stoppable: true,
      doneAfter: { at: now - 30e3, archive: true, byUser: true },
    },
    {
      name: 'DoneE',
      status: 'unread',
      since: now - 2 * 60e3,
      asks: false,
      stoppable: false,
      doneAfterKept: { at: now - 45e3, why: 'Last reply asks a question' },
    },
  ];
  var picked = [];
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var seen = {};
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle';
          s.snoozedUntil = undefined;
          s.raised = undefined;
          if (l.hidden || l.device || s.visitor || s.archived || s.helper || s.bot || s.orchestrator || seen[s.key] || picked.length >= plan.length) return;
          seen[s.key] = true;
          var spec = plan[picked.length];
          s.status = spec.status;
          s.statusSince = spec.since;
          s.lastActivity = spec.since;
          s.asks = spec.asks;
          s.need = spec.need;
          s.hosted = false;
          s.stoppable = spec.stoppable;
          s.live = true;
          s.background = undefined;
          s.running = undefined;
          s.agents = undefined;
          s.waitingHelpers = undefined;
          s.queued = undefined;
          s.queuedAt = undefined;
          s.doneAfter = spec.doneAfter;
          s.doneAfterKept = spec.doneAfterKept;
          s.title = spec.name;
          (window.__madeSessions = window.__madeSessions || {})[s.key] = s;
          picked.push({ key: s.key, lane: l.id, name: spec.name });
        });
      });
      return board;
    });
  };

  var title = function () { var t = q('.ca-sessinsp-title'); return t ? t.textContent : null; };
  var box = function () { return q('.ca-sessinsp .ca-composer textarea'); };
  var row = function (i) { return document.getElementById('row-' + picked[i].lane + '::' + picked[i].key); };
  var on = function (name) { return until(function () { return title() === name; }, 5000, 'title ' + name); };
  var pickRow = async function (i) {
    var r = row(i);
    r.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    r.click();
    await on(picked[i].name);
    await wait(80);
  };
  var sendDoneChord = function (el) {
    key(el, { key: 'Enter', altKey: true, metaKey: !linux, ctrlKey: linux });
  };

  (async function () {
    try {
      say('done-after check: waiting for list');
      await until(function () { return picked.length === plan.length && row(0) && row(2) && row(3) && row(4); }, 20000, 'five picked rows');
      await wait(250);

      // 1. ⌥⌘⏎ (Ctrl+Alt+Enter on Linux) sends with doneAfter and advances to DoneB.
      await pickRow(0);
      type(box(), 'Wrap up the README');
      sendDoneChord(box());
      await on('DoneB');
      var firstSend = calls('send_to_session')[0];
      check(
        '⌥⌘⏎ sends with doneAfter and advances to next waiting session',
        title() === 'DoneB' && !!firstSend && firstSend[1].key === picked[0].key && firstSend[1].text === 'Wrap up the README' && firstSend[1].doneAfter === true,
        title() + ' / ' + JSON.stringify(firstSend && firstSend[1]),
      );

      // 2. Split Send pill caret opens upward with platform keycap and sends with doneAfter.
      type(box(), 'Push the final commit');
      var caret = await until(function () { return q('.ca-sessinsp .ca-composer-send.is-split-caret'); }, 3000, 'split send caret');
      caret.click();
      var menu = await until(function () { return q('.ca-sessinsp .ca-send-menu'); }, 3000, 'send menu');
      var mr = menu.getBoundingClientRect();
      var cr = caret.getBoundingClientRect();
      check('send menu opens upward inside the viewport without clipping', mr.top >= 0 && mr.bottom <= cr.top + 4, 'menu ' + Math.round(mr.top) + '..' + Math.round(mr.bottom) + ' vs caret top ' + Math.round(cr.top));
      var doneItem = all('.ca-menu-item', menu).filter(function (b) { return /Send.*mark done/i.test(b.textContent); })[0];
      var expectedKey = linux ? 'Ctrl+Alt+Enter' : '⌥⌘⏎';
      var shownKey = doneItem ? all('kbd', doneItem).map(function (k) { return k.textContent; }).join(linux ? '+' : '') : '';
      check('send menu shows Send and mark done with platform shortcut', !!doneItem && shownKey === expectedKey, shownKey + ' vs ' + expectedKey);
      doneItem.click();
      await until(function () { return calls('send_to_session').length === 2; }, 3000, 'second send_to_session');
      var secondSend = calls('send_to_session')[1];
      check(
        'picking Send and mark done from the caret sends with doneAfter',
        !!secondSend && secondSend[1].key === picked[1].key && secondSend[1].text === 'Push the final commit' && secondSend[1].doneAfter === true,
        JSON.stringify(secondSend && secondSend[1]),
      );

      // 3. Working session: split Done strip button, context menu item, bare /done, and main Done button preserves immediate mark done.
      await pickRow(2);
      var doneSplit = await until(function () {
        return all('.ca-sessinsp .ca-hotkeys .ca-hotkey-split').filter(function (s) {
          var main = q('.is-split-main', s);
          return main && main.textContent.indexOf('Done') === 0;
        })[0];
      }, 3000, 'Done split strip button');
      check('working session shows Done as a split button on the strip', !!doneSplit && !!q('.is-split-more', doneSplit));
      var labels = await menuOf(q('.ca-sessinsp-head'), { clientX: 40, clientY: 40 });
      check('working session menu offers Done after this turn', labels.indexOf('Done after this turn') >= 0, labels.join(' | '));
      type(box(), '/done');
      box().setSelectionRange(5, 5);
      box().dispatchEvent(new Event('select', { bubbles: true }));
      var slashOption = await until(function () {
        return all('.ca-sessinsp .ca-slash-row').filter(function (i) { return /\/done/.test(i.textContent); })[0];
      }, 3000, '/done slash option');
      check('/done appears in the slash menu', !!slashOption, slashOption && slashOption.textContent);
      key(box(), { key: 'Enter' });
      await until(function () { return calls('set_session_done_after').length === 1; }, 3000, 'set_session_done_after from /done');
      var armCall = calls('set_session_done_after')[0];
      check('bare /done on a working session arms done-after-turn', !!armCall && armCall[1].key === picked[2].key && armCall[1].armed === true, JSON.stringify(armCall && armCall[1]));

      // 4. Armed working session: row chip, clickable cancel chip in header, Done · after on strip.
      await pickRow(3);
      var rowArmed = q('.ca-doneafterchip', row(3));
      var headArmed = await until(function () { return q('.ca-sessinsp-head .ca-doneafterchip.is-cancel'); }, 3000, 'armed header chip');
      var armedMain = all('.ca-sessinsp .ca-hotkeys .ca-hotkey-split .is-split-main').filter(function (b) { return b.textContent.indexOf('Done') === 0; })[0];
      check('armed session shows compact chip in row and cancel chip in header', !!rowArmed && /Done after/.test(rowArmed.textContent) && /Done after turn/.test(headArmed.textContent));
      check('armed session strip Done button shows · after hint', !!armedMain && /· after/.test(armedMain.textContent), armedMain && armedMain.textContent);
      headArmed.click();
      await until(function () { return calls('set_session_done_after').length === 2; }, 3000, 'cancel done_after');
      var cancelCall = calls('set_session_done_after')[1];
      check('clicking the header chip disarms done-after-turn', !!cancelCall && cancelCall[1].key === picked[3].key && cancelCall[1].armed === false, JSON.stringify(cancelCall && cancelCall[1]));

      // 5. Bounced session: amber Not marked done chip in row & header, and `/done <prompt>` sends with doneAfter.
      await pickRow(4);
      var rowKept = q('.ca-doneafterkept', row(4));
      var headKept = await until(function () { return q('.ca-sessinsp-head .ca-doneafterkept'); }, 3000, 'kept header chip');
      check(
        'bounced session shows Not marked done chip in row and header with reason',
        !!rowKept && /Not marked done/.test(rowKept.textContent) && /Not marked done: Last reply asks a question/.test(headKept.textContent),
        headKept && headKept.textContent,
      );
      type(box(), '/done Fix the flaky test');
      key(box(), { key: 'Enter' });
      await until(function () { return calls('send_to_session').length === 3; }, 3000, 'send_to_session from /done <prompt>');
      var slashSend = calls('send_to_session')[2];
      check(
        '/done <prompt> sends the prompt with doneAfter',
        !!slashSend && slashSend[1].key === picked[4].key && slashSend[1].text === 'Fix the flaky test' && slashSend[1].doneAfter === true,
        JSON.stringify(slashSend && slashSend[1]),
      );

      // 6. Primary Done strip button on a working session preserves the existing two-tap safeguard:
      // first click warns it's still working, second click calls session_done with stop: true.
      await pickRow(2);
      var doneMain = all('.ca-sessinsp .ca-hotkeys .ca-hotkey-split .is-split-main').filter(function (b) { return b.textContent.indexOf('Done') === 0; })[0];
      doneMain.click();
      var toast = await until(function () { return q('.ca-toast'); }, 3000, 'still-working toast');
      check('first click on primary Done warns that the working session is still working', calls('session_done').length === 0 && /still working/i.test(toast.textContent), toast.textContent);
      doneMain.click();
      await until(function () { return calls('session_done').length === 1; }, 3000, 'second-click session_done');
      var doneCall = calls('session_done')[0];
      check('second click on primary Done marks done immediately with stop: true', !!doneCall && doneCall[1].key === picked[2].key && doneCall[1].stop === true, JSON.stringify(doneCall && doneCall[1]));
    } catch (e) {
      return stopped(e);
    }
    done();
  })();
})();
