// Checks the end of a session's one-line row (RowEnd.tsx): its place and its PRs are columns, at
// one x down the list whatever each row has; it says nothing its heading does (Asks you); a row
// selected or pointed at has the same end as at rest; and nothing of it is cut off. Resting the
// pointer on a session's PRs (SessionPrs.tsx) brings up its card, of the PR alone or of every one,
// and a click on one there shows it in PRs.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/row-end-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.removeItem('codealong.sessionRows');
  // One session with three open PRs, and all a row's end can say at once.
  var KEY = 'claude:claude:checkout-approval';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (b) {
      b.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === KEY) s.insight = Object.assign({}, s.insight, { risk: 3 }); }); });
      b.prs.filter(function (x) { return x.state !== 'merged' && x.state !== 'closed'; }).slice(0, 3).forEach(function (x, i) {
        x.sessions = x.sessions.concat([{ key: KEY, title: 'Add a guest checkout' }]);
        x.checks = { passed: 1, failed: 0, pending: 0, skipped: 0, failing: [] };
        x.merge = 'clean';
        x.state = i === 1 ? 'changes' : 'open';
        delete x.turn;
      });
      return b;
    });
  };
  var rows = function () { return all('.ca-sessionlist .ca-lane.is-agent').filter(function (r) { return q('.ca-rowend', r); }); };
  var icon = function (r) { return q('.ca-rowend-pr .ca-prglyph', r); };
  var crowded = function () { return q('.ca-sessionlist [id$="::' + KEY + '"]'); };
  await waitFor(function () { return rows().length > 5 && crowded() && icon(crowded()); });
  var lefts = function (sel) { return Array.from(new Set(rows().map(function (r) { return Math.round(q(sel, r).getBoundingClientRect().left); }))); };
  check('every row’s place starts at one x', lefts('.ca-rowend-place').length === 1, lefts('.ca-rowend-place').join(' '));
  check('and its PRs', lefts('.ca-rowend-pr').length === 1, lefts('.ca-rowend-pr').join(' '));
  check('none says Asks you or Landed', !rows().some(function (r) { return /Asks you|Landed$/.test(q('.ca-rowend', r).textContent); }));
  var cut = rows().filter(function (r) { return q('.ca-rowend', r).getBoundingClientRect().right > q('.ca-seg-age', r).getBoundingClientRect().left + 1; });
  check('nothing of an end runs under the age', cut.length === 0, cut.length + ' rows');
  var row = crowded();
  var before = q('.ca-rowend', row).outerHTML;
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
  await waitFor(function () { return row.getAttribute('aria-selected') === 'true'; });
  check('selected, its end is as it was at rest', q('.ca-rowend', row).outerHTML === before);
  // At the narrowest the board gets, the words give way, and never the title or the columns.
  var board = q('.ca-board');
  board.style.flex = '0 0 452px';
  board.style.width = '452px';
  await wait(200);
  var box = function (sel) { return q(sel, crowded()).getBoundingClientRect(); };
  check('narrow, the title keeps room', box('.ca-agentline-title').width >= 60, Math.round(box('.ca-agentline-title').width) + 'px');
  check('the columns stay clear of the age and of the words', box('.ca-rowend-pr').right <= box('.ca-seg-age').left + 1 && box('.ca-rowend-words').right <= box('.ca-rowend-place').left + 1);
  check('and what waits on you is the last word to go', /Destructive|Needs approval/.test(q('.ca-rowend-words > .ca-insight', crowded()).textContent) && q('.ca-rowend-words > .ca-insight', crowded()).getBoundingClientRect().top < box('.ca-rowend-words').bottom - 5);
  board.style.flex = '';
  board.style.width = '';
  var over = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  over(icon(crowded()));
  var card = await waitFor(function () { return q('.ca-prscard'); });
  var open = all('.ca-prscard-row:not(.is-over)', card);
  check('its card lists every open PR it counts', open.length >= 3 && open.length === Number(q('.ca-rowend-count', crowded()).textContent), open.length + ' of ' + q('.ca-rowend-count', crowded()).textContent);
  var n = q('code', open[1]).textContent;
  q('.ca-prscard-main', open[1]).click();
  var shown = await waitFor(function () { return q('.ca-prpanel .ca-insp-call'); });
  check('a click on one shows it beside the list, whose row stays selected', shown.textContent === n && crowded().getAttribute('aria-selected') === 'true', shown.textContent + ' for ' + n);
  done();
})().catch(stopped);
