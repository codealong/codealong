// Checks that a kept window at its minimum 240px height with a wrapped API error and a folded
// account-limit warning scrolls so both the blocker's recovery action and the reply box's Send
// button stay reachable and clickable (SessionPanel.css `:has(> .ca-blocker-stack)`).
// @fixture-run: PREVIEW_SIZE=400,240 scripts/preview.sh kept '' scripts/preview/blocker-fit-check.js
(function () {
  var get = function (file) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', file, false);
    xhr.send();
    return xhr.status === 200 ? JSON.parse(xhr.responseText) : null;
  };

  var board = get('./board.json');
  var picked = null;
  board.lanes.forEach(function (l) {
    l.sessions.forEach(function (s) {
      if (!picked && !l.hidden && !l.device && !s.archived && !s.visitor && s.harness === 'claude') picked = s;
    });
  });
  if (!picked) { stopped('no Claude Code session for the kept blocker fit check'); return; }
  var key = picked.key;
  var acct = picked.account;
  var at = Date.now() - 12 * 60e3;
  var lifts = Date.now() + 94 * 60e3;
  localStorage.setItem('codealong.preview.peek', key);

  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd) {
    var p = real.apply(this, arguments);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      b.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.account === acct) s.limit = undefined;
          if (s.key !== key) return;
          s.status = 'error';
          s.statusSince = at;
          s.lastActivity = at;
          s.live = true;
          s.asks = false;
          s.stalledSince = null;
          s.snoozedUntil = undefined;
          s.limit = undefined;
          s.cutOff = undefined;
          s.signedOut = undefined;
          s.apiError = {
            at: at,
            said: 'failed to construct executor: unknown model key MODEL_PLACEHOLDER_M532: model not found.',
          };
          s.connectionLost = undefined;
        });
      });
      (b.usage || []).forEach(function (u) {
        if (u.account !== acct) return;
        u.needsSignIn = false;
        u.loading = false;
        u.noLimits = false;
        u.extraUsable = false;
        u.meters = [
          { key: 'session', label: '5h', window: '5-hour session', percent: 100, resetsAt: lifts, severity: 'critical', model: null },
        ];
      });
      return b;
    });
  };

  var rect = function (el) { return el.getBoundingClientRect(); };
  var visibleIn = function (el, card) {
    var r = rect(el);
    var c = rect(card);
    if (r.top < c.top - 1 || r.bottom > c.bottom + 1) return false;
    var hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return !!hit && el.contains(hit);
  };

  (async function () {
    try {
      var blocker = await until(function () {
        var b = q('.ca-reply .ca-blocker');
        return b && q('.ca-blocker-also', b) ? b : null;
      }, 20000, 'the blocker card with its folded account limit');
      await wait(100);
      var card = blocker.closest('.ca-reply');
      check('the short kept card enables whole-card scrolling', card.scrollHeight > card.clientHeight + 1 && getComputedStyle(card).overflowY === 'auto', card.clientHeight + ' of ' + card.scrollHeight + ' (' + getComputedStyle(card).overflowY + ')');
      check('the account limit folded into the API error card', !!q('.ca-blocker-also', blocker), blocker.textContent);

      var tryAgain = all('.ca-blocker-actions button', blocker).filter(function (b) { return b.textContent === 'Try again'; })[0];
      check('Try again is rendered', !!tryAgain, all('.ca-blocker-actions button', blocker).map(function (b) { return b.textContent; }).join(' | '));
      tryAgain.scrollIntoView({ block: 'center' });
      await wait(50);
      check('Try again can be scrolled into view and hit-tested', visibleIn(tryAgain, card), JSON.stringify({ btn: rect(tryAgain), card: rect(card) }));
      tryAgain.click();
      await until(function () { return calls('send_to_session').length === 1; }, 3000, 'Try again sending');

      var textarea = q('.ca-composer-field textarea', card);
      var sendBtn = q('.ca-composer-send', card);
      textarea.scrollIntoView({ block: 'end' });
      await wait(50);
      type(textarea, 'Checking reachability');
      sendBtn.scrollIntoView({ block: 'end' });
      await wait(50);
      check('Send can be scrolled into view and hit-tested', !sendBtn.disabled && visibleIn(sendBtn, card), JSON.stringify({ btn: rect(sendBtn), card: rect(card), disabled: sendBtn.disabled }));
      sendBtn.click();
      await until(function () { return calls('send_to_session').length === 2; }, 3000, 'Send sending');
      check('both Try again and Send dispatched messages', calls('send_to_session')[1][1].text === 'Checking reachability', JSON.stringify(calls('send_to_session')));
    } catch (e) {
      return stopped(e);
    }
    done();
  })();
})();
