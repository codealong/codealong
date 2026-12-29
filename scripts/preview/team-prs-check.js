// @fixture-run: PREVIEW_WAIT=30000 PREVIEW_INIT=scripts/preview/team-prs-init.js scripts/preview.sh prs '' scripts/preview/team-prs-check.js
// A teammate's shared sessions show on the PRs they worked on, with their name: on the PR's row, in
// its panel, and with a click in Sessions, read only. Their agent at work on a PR of yours doesn't
// put it in Fixing or Working, and nothing here opens or peeks at theirs.
(async function () {
  function choose(row) {
    row.dispatchEvent(new MouseEvent('mousedown', {bubbles: true, button: 0}));
    row.dispatchEvent(new MouseEvent('mouseup', {bubbles: true, button: 0}));
  }
  function rowOf(pr) { return all('.ca-prrow').find(function (r) { var n = q('.ca-prrow-num', r); return n && n.textContent === '#' + pr.number && q('.ca-lane-headline', r).textContent === pr.title; }); }
  function lineOf(title) { return all('.ca-prinsp-head .ca-psline').find(function (l) { return l.textContent.includes(title); }); }
  async function panelOf(pr) {
    choose(await waitFor(function () { return rowOf(pr); }, null, 'the row of #' + pr.number));
    await waitFor(function () { return rowOf(pr).classList.contains('is-selected'); }, null, '#' + pr.number + ' picked');
  }

  await waitFor('.ca-prrow');
  var prs = await waitFor(function () { return window.teamPrs; });
  if (!prs.theirs || !prs.yours) return stopped('needs an open PR of someone else’s and one of yours with a session');

  var chip = await waitFor(function () { var r = rowOf(prs.theirs); return r && all('.ca-sesschip', r).find(function (c) { return c.textContent.includes('Back off between failed charges'); }); }, null, 'Sam’s session on the PR’s row');
  check('the PR’s row names the session its author shares, and whose it is', /Sam’s, shared with the team/.test(chip.title) && !/Claude/.test(chip.title), chip.title);

  await panelOf(prs.yours);
  var help = await waitFor(function () { return lineOf('Check the retry copy'); }, null, 'Sam’s session on your PR');
  check('one on your PR is beside your own', all('.ca-prinsp-head .ca-psline').length > 1 && q('.ca-devbadge.is-teammate', help).textContent === 'Sam');
  check('and isn’t its primary', !q('.ca-psline-primary', help));

  await panelOf(prs.theirs);
  var line = await waitFor(function () { return lineOf('Back off between failed charges'); }, null, 'Sam’s session in the panel');
  check('its panel lists the session with their name, and no worktree of theirs to show', q('.ca-devbadge.is-teammate', line).textContent === 'Sam' && !q('.ca-sessinsp-lane', line));
  check('nothing offers to open it where it runs', !/double-click/.test(q('.ca-sessinsp-kin', line).title), q('.ca-sessinsp-kin', line).title);

  q('.ca-sessinsp-kin', line).click();
  await waitFor(function () { return q('.ca-sessinsp .ca-thread') && q('.ca-sessinsp .ca-thread').textContent.includes('twice as long'); }, null, 'its conversation in Sessions');
  check('a click shows it in Sessions, its person listed', all('.ca-whose button[aria-pressed=true]').map(function (b) { return b.textContent; }).join() === 'Mine,Sam' && !!q('.ca-lane.is-selected .ca-devbadge.is-teammate'));
  check('its header has the PR it opened, though its worktree is on main', q('.ca-sessinsp').textContent.includes('#' + prs.theirs.number), q('.ca-sessinsp').textContent.slice(0, 200));
  check('nothing to send its agent', !all('.ca-sessinsp textarea').some(function (t) { return /^Message to/.test(t.getAttribute('aria-label') || ''); }));
  done();
})().catch(stopped);
