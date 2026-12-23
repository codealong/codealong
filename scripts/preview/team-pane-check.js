// @fixture-run: PREVIEW_INIT=scripts/preview/team-pane-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-pane-check.js
// The conversation beside Team's Inbox: it shows what its row is, starts afresh for another team's,
// and a PR linked in one shows in PRs.
(async function () {
  function button(name) {
    return all('.ca-teampane button').find(function (b) { return b.getAttribute('aria-label') === name || b.textContent.trim() === name; });
  }
  function row(words) { return waitFor(function () { return all('.ca-team-inbox .ca-teamrow').find(function (r) { return r.textContent.includes(words); }); }); }
  async function pick(words) { (await row(words)).dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true, button: 0})); }
  function shows(words) { return waitFor(function () { return q('.ca-teampane .ca-team-messages') && q('.ca-teampane .ca-team-messages').textContent.includes(words); }); }

  await pick('retry change is up');
  await shows('The retry change is up');
  button('Select for draft').click();
  await waitFor(function () { return button('Draft new session'); });
  await pick('onboarding guide');
  await shows('onboarding guide');
  check('another team’s channel of the same name starts with nothing picked', !button('Draft new session'));

  await pick('retry change is up');
  await shows('The retry change is up');
  q('.ca-teampane .ca-team-attachment').click();
  await waitFor(function () { return q('.ca-prpanel .ca-insp-call') && q('.ca-prpanel .ca-insp-call').textContent === '#84'; });
  check('a linked PR shows in PRs, in the panel every PR has', !q('.ca-team-main'));
  all('.ca-nav').find(function (b) { return b.querySelector('.ca-nav-label') && b.querySelector('.ca-nav-label').textContent === 'Team'; }).click();
  await waitFor('.ca-team-inbox');

  (await waitFor(function () { return viewChoice('Saved', 'Show'); })).click();
  q('.ca-viewmenu-btn').click();
  for (var words of ['Older note one', 'Older note two']) {
    await pick(words);
    var lit = await waitFor(function () { var m = q('.ca-teampane article.is-selected'); return m && m.textContent.includes(words) && m; });
    var feed = q('.ca-teampane .ca-team-messages').getBoundingClientRect(), at = lit.getBoundingClientRect();
    check('a saved message is lit and in view: ' + words, at.top >= feed.top - 1 && at.bottom <= feed.bottom + 1);
  }
  var typing = q('.ca-teampane textarea');
  typing.focus();
  typing.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape', bubbles: true, cancelable: true}));
  await waitFor(function () { return !q('.ca-teampane'); }, 5000, 'Esc from its reply box closing it');
  check('Esc from its reply box closes it, as its strip says', !!q('.ca-team-inbox'));
  done();
})().catch(stopped);
