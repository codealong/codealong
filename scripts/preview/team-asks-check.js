// A teammate's agent's question about a PR (TeamAsks.tsx) in the waiting window: the PR waits on
// you with it though GitHub asks for no review and an agent of yours is still reviewing it; it
// shows over the box, said to be an agent's; Answer puts the cursor in the box; Comment posts what
// was written on the PR; and Done puts one away for good without posting.
// @fixture-run: PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/team-asks-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/team-asks-check.js
(async function () {
  var asks = function () { return all('.ca-teamask'); };
  var button = function (el, word) { return [].slice.call(el.querySelectorAll('button')).find(function (b) { return b.textContent.trim() === word; }); };
  window.teamAsks.push({ id: 'q2', project: 'Northwind', from: 'Sam', bot: 'Triage', text: 'Can this wait for the release?', at: Date.now() - 60e3 });
  await waitFor(function () { return asks().length > 0; });
  check('the PR waits on you with the question', q('.ca-prreview .ca-insp-call').textContent.trim() === '#' + window.askedPr);
  check('it’s said to be an agent’s', q('.ca-teamask-who').textContent.trim() === 'Sam’s agent asks');
  check('it’s over the box', !!(q('.ca-teamasks').compareDocumentPosition(q('.ca-prreview-box')) & Node.DOCUMENT_POSITION_FOLLOWING));
  var box = q('.ca-prreview-box textarea');
  document.activeElement && document.activeElement.blur();
  button(asks()[0], 'Answer').click();
  await waitFor(function () { return document.activeElement === box; });
  check('Answer puts the cursor in the box', document.activeElement === box && box.value === '');
  var filled = all('.ca-prreview-box .ca-btn--primary').map(function (b) { return b.textContent.trim(); });
  check('Comment, which answers, is the filled button rather than Approve', filled.join() === 'Comment', filled.join() || 'none');
  var before = asks().length;
  button(asks()[0], 'Done').click();
  await waitFor(function () { return calls('team_asks_done').length === 1; });
  check('Done puts that one away', sent('team_asks_done')[0].ids.join() === 'q1');
  check('and posts nothing', calls('review_pr').length === 0);
  await waitFor(function () { return asks().length === before - 1 || asks().length === 0; });
  check('it’s gone from over the box', !asks().some(function (a) { return a.textContent.indexOf('five retries') >= 0; }));
  done();
})().catch(stopped);
