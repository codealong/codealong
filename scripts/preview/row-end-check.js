// Checks the end of a session's one-line row (RowEnd.tsx): its place and its PRs are columns, at
// one x down the list whatever each row has; it says nothing its heading does (Asks you); a row
// selected or pointed at has the same end as at rest; and nothing of it is cut off. Resting the
// pointer on a session's PRs (SessionPrs.tsx) brings up its card, of the PR alone or of every one,
// and a click on one there shows it in PRs.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/row-end-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.removeItem('codealong.sessionRows');
  var rows = function () { return all('.ca-sessionlist .ca-lane.is-agent').filter(function (r) { return q('.ca-rowend', r); }); };
  var icon = function (r) { return q('.ca-rowend-pr .ca-prglyph', r); };
  await waitFor(function () { return rows().length > 5 && rows().some(icon); });
  var lefts = function (sel) { return Array.from(new Set(rows().map(function (r) { return Math.round(q(sel, r).getBoundingClientRect().left); }))); };
  check('every row’s place starts at one x', lefts('.ca-rowend-place').length === 1, lefts('.ca-rowend-place').join(' '));
  check('and its PRs', lefts('.ca-rowend-pr').length === 1, lefts('.ca-rowend-pr').join(' '));
  check('none says Asks you or Landed', !rows().some(function (r) { return /Asks you|Landed$/.test(q('.ca-rowend', r).textContent); }));
  var cut = rows().filter(function (r) { return q('.ca-rowend', r).getBoundingClientRect().right > q('.ca-seg-age', r).getBoundingClientRect().left + 1; });
  check('nothing of an end runs under the age', cut.length === 0, cut.length + ' rows');
  var row = rows().filter(icon)[0];
  var before = q('.ca-rowend', row).outerHTML;
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
  await waitFor(function () { return row.getAttribute('aria-selected') === 'true'; });
  check('selected, its end is as it was at rest', q('.ca-rowend', row).outerHTML === before);
  var over = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var many = rows().filter(function (r) { return q('.ca-rowend-count', r); })[0];
  over(icon(many || row));
  var card = await waitFor(function () { return q('.ca-hovercard'); });
  if (many) {
    check('its card lists every open PR it counts', all('.ca-prscard-row:not(.is-over)', card).length === Number(q('.ca-rowend-count', many).textContent));
    q('.ca-prscard-main', card).click();
    check('a click on one shows it in PRs', !!(await waitFor(function () { return q('.ca-prrow[aria-selected="true"]'); })));
  } else check('its card is the PR’s own', /#\d+/.test(card.textContent), card.textContent.slice(0, 80));
  done();
})().catch(stopped);
