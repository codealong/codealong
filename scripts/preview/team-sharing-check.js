// @fixture-run: PREVIEW_INIT=scripts/preview/team-sharing-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions Kestrel scripts/preview/team-sharing-check.js
// Team settings › Sharing on a computer with a few sessions in many worktrees: what teammates see is
// beside the choices and follows them, the worktrees nobody works in are folded, a tick changes
// nothing until it's approved at the foot, and the tabs and the dialog stay put from tab to tab.
(async function () {
  function button(word) { return all('.ca-team-settings button').find(function (b) { return b.textContent.trim() === word; }); }
  function option(word) { return all('.ca-share-option').find(function (l) { return l.textContent.indexOf(word) === 0; }).querySelector('input'); }
  function amount(word, level) {
    var row = all('.ca-share-option.is-amount').find(function (r) { return r.querySelector('span').textContent === word; });
    return all('[role=radio]', row).find(function (b) { return b.textContent === level; });
  }
  function rows() { return all('.ca-share-row .ca-share-title strong').map(function (t) { return t.textContent; }); }
  function box(sel) { var r = q(sel).getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round).join(); }
  (await waitFor(function () { return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; }); })).click();
  (await waitFor('.ca-team [aria-label="Team settings"]')).click();
  await waitFor('.ca-team-settings .ca-tabs');
  var dialog = box('.ca-team-settings'), tabs = box('.ca-team-settings .ca-tabs');
  button('Sharing').click();
  await waitFor(function () { return rows().length === 4; });
  check('the dialog and its tabs stay where they were', box('.ca-team-settings') === dialog && box('.ca-team-settings .ca-tabs') === tabs, box('.ca-team-settings') + ' was ' + dialog);
  check('sessions only, newest first, a repository at a time', rows().join('|') === 'Fix the invoice totals|Retry a failed charge once|Plan gift cards for the holidays|Write the API guide’s first chapter', rows().join('|'));
  var folds = all('.ca-share-repo summary').map(function (s) { return s.textContent; });
  check('the other worktrees are folded, with how many there are', folds.length === 2 && folds.every(function (f) { return /^\d+ more worktrees with no sessions$/.test(f); }) && !q('.ca-share-repo details[open]'), folds.join('|'));
  check('nothing to approve', q('.ca-team-foot [role=status]').textContent === 'Sharing with 2 teammates' && !button('Update sharing') && !!button('Stop sharing'));
  function fits(what) {
    var choices = q('.ca-share-choices'), last = option('Ask teammates').closest('label').getBoundingClientRect();
    check(what, choices.scrollHeight <= choices.clientHeight && last.bottom < q('.ca-share-panes').getBoundingClientRect().bottom, choices.scrollHeight + ' in ' + choices.clientHeight);
  }
  function suggested() { return /Suggested by the team settings of kestrel\/storefront\.$/.test(option('Ask teammates').closest('label').textContent); }
  check('a repo’s suggestion isn’t said of what’s on already', !suggested());
  fits('every choice fits without scrolling');
  check('bots and protected accounts share nothing until picked', amount('Bots', 'Nothing').getAttribute('aria-checked') === 'true' && amount('Protected accounts', 'Nothing').getAttribute('aria-checked') === 'true');
  option('Ask teammates').click();
  await waitFor(suggested);
  fits('with a repo’s suggestion too');
  button('Cancel').click();
  await waitFor(function () { return !suggested() && !button('Update sharing'); });

  option('Helpers').click();
  amount('Protected accounts', 'Titles').click();
  await waitFor(function () { return rows().length === 6; });
  var helper = all('.ca-share-row.is-helper');
  check('a helper goes under the session that started it', helper.length === 1 && helper[0].previousElementSibling.textContent.includes('Fix the invoice totals'));
  check('what they don’t see yet is marked', all('.ca-share-row em').length === 2 && all('.ca-share-row').filter(function (r) { return r.textContent.includes('Title only'); }).length === 1);
  check('the foot says what the change comes to', q('.ca-team-foot [role=status]').textContent === 'Adds helpers and protected accounts by title.', q('.ca-team-foot [role=status]').textContent);
  check('and nothing went yet', window.teamPublished.length === 0);
  button('Members').click();
  await waitFor('#ca-team-options-members:not([hidden])');
  button('Sharing').click();
  check('another tab keeps what you picked', option('Helpers').checked && !!button('Update sharing'));
  button('Cancel').click();
  await waitFor(function () { return rows().length === 4; });
  check('Cancel goes back to what’s shared', !option('Helpers').checked && !button('Update sharing'));

  function closed() { return all('.ca-share-row').filter(function (r) { return r.textContent.includes('Title only'); }).length; }
  amount('Bots', 'Titles').click();
  await waitFor(function () { return rows().length === 6; });
  check('bots by title: each and what it starts, none of which open', closed() === 2 && rows().includes('Sort the new issues'));
  amount('Bots', 'Everything').click();
  option('Helpers').click();
  await waitFor(function () { return rows().length === 7 && closed() === 0; });
  check('everything of bots goes by the choices above', q('.ca-team-foot [role=status]').textContent === 'Adds helpers and bots in full.', q('.ca-team-foot [role=status]').textContent);
  button('Cancel').click();
  await waitFor(function () { return rows().length === 4; });

  option('Conversations').click();
  await waitFor(function () { return option('Pictures and files').disabled; });
  check('a choice goes with the one it’s part of', q('.ca-team-foot [role=status]').textContent === 'Takes away conversations.');
  (await waitFor(function () { var b = button('Update sharing'); return b && !b.disabled && b; })).click();
  await waitFor(function () { return window.teamPublished.length === 1 && !!button('Stop sharing'); });
  check('approving names the repositories listed', window.teamPublished[0].scope === 'scope-' && window.teamPublished[0].options.conversations === false && window.teamPublished[0].options.titles === true);

  // The project takes in another repository: it waits here, with no choice changed.
  window.teamNewRepo = 'kestrel/mobile';
  button('Close') || q('.ca-team-settings [aria-label="Close"]').click();
  await waitFor(function () { return !q('.ca-team-settings'); });
  // What's shared leaves the new one out until then, as the engine's does.
  (await waitFor('.ca-team [aria-label="Team settings"]')).click();
  (await waitFor(function () { return button('Sharing'); })).click();
  await waitFor(function () { return /Adds the mobile repository/.test(q('.ca-team-foot [role=status]').textContent); });
  check('a repository the project took in waits, marked', all('.ca-share-repo h4').some(function (h) { return /mobile/.test(h.textContent) && !!h.querySelector('em'); }));

  button('Stop sharing').click();
  await waitFor(function () { return q('.ca-team-foot [role=status]').textContent === 'Not sharing'; });
  check('Stop sharing withdraws it all', window.teamPublished[1].options.activity === false && !q('.ca-share-list'));
  done();
})().catch(stopped);
