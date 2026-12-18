// @fixture-run: PREVIEW_INIT=scripts/preview/team-sessions-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-sessions-check.js
(async function () {
  function pick(word) { all('.ca-session-people button').find(function (b) {return b.textContent === word;}).click(); }
  function rows(n) { return waitFor(function () {return all('.ca-shared-row').length === n;}); }
  await rows(3);
  var helper = q('.ca-shared-row.is-helper');
  check('helper under the session on the right computer', helper.textContent.includes('Check sign-in') &&
    helper.previousElementSibling.textContent.includes('account setup'));
  check('all projects starts with local and shared sessions', !!q('.ca-lane:not(.ca-shared-row)') && q('.ca-session-people button[aria-pressed=true]').textContent === 'All');
  pick('Mine'); await rows(0);
  check('mine keeps local sessions', !!q('.ca-lane'));
  pick('All'); await rows(3);
  pick('Sam'); await rows(2);
  check('one person hides private rows', !q('.ca-lane:not(.ca-shared-row)') && q('.ca-shared-row').textContent.includes('account setup'));
  pick('Maya'); await rows(3);
  pick('Maya'); await rows(2);
  check('filtering reads no transcripts', window.teamReads.length === 0);
  q('.ca-shared-row.is-helper button').click();
  await waitFor('.ca-team-transcript');
  // The transcript is drawn before its effect asks for the page, and a slow runner's poll
  // lands between the two: wait for the read itself.
  var read = await waitFor(function () { return window.teamReads[0]; }, null, 'the transcript asked for its page');
  check('opens from the publishing computer in the right team', read.project === 'Kestrel' && read.member === 'laptop');
  var box = await waitFor('.ca-team-compose textarea');
  box.focus();
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(box,'Can you review @sa');
  box.dispatchEvent(new Event('input',{bubbles:true}));
  box.dispatchEvent(new KeyboardEvent('keyup',{key:'a',bubbles:true}));
  (await waitFor('.ca-mention-options button')).click();
  await waitFor(function () { return box.value.trim() === 'Can you review @Sam'; });
  check('completion uses the person', box.value.trim() === 'Can you review @Sam');
  q('.ca-team-compose [aria-label=Send]').click();
  var sent = await waitFor(function () { return window.teamPosts.find(function (w) {return w.change.kind === 'post';}); });
  check('discussion targets that publisher and mentions the person', sent.change.post.topic.owner === 'laptop' && sent.change.post.topic.id === 'helper' && sent.change.post.mention.join() === 'sam');
  all('.ca-side .ca-nav').find(function (b) {return b.querySelector('.ca-nav-label')?.textContent === 'Sessions';}).click();
  await rows(2);
  window.__emit('reveal', window.mineTarget);
  await rows(3);
  check('opening a personal session widens a teammate-only filter', !!q('.ca-lane:not(.ca-shared-row)'));
  var prompt = await waitFor('.ca-composer-field textarea');
  prompt.focus();
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(prompt,'@Maya look at this');
  prompt.dispatchEvent(new Event('input',{bubbles:true}));
  var share = await waitFor(function () { return all('.ca-composer button').find(function (b) {return b.textContent.includes('Draft in team discussion');}); });
  check('typing in the agent prompt posts nothing', window.teamPosts.length === 1);
  share.click();
  await waitFor(function () {return q('.ca-team-compose textarea')?.value === '@Maya look at this';});
  check('sharing stages a separate draft for review', window.teamPosts.length === 1 && q('.ca-team-head').textContent.includes('Northwind'));
  done();
})().catch(stopped);
