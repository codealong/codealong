// A bot's draft of your reply to a teammate's agent's question (TeamAsks.tsx) in the waiting
// window: the draft shows under the question as it would be posted, its note to you apart; Post
// reply is the one filled button and posts just those words, which Comment's key does too with
// nothing written; Edit puts it in the box, where Comment posts what you make of it; and while the
// bot is still on one, it says so and takes your own answer.
// @fixture-run: PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/ask-draft-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/team-asks-init.js PREVIEW_WAIT=60000 scripts/preview.sh waiting '' scripts/preview/ask-draft-check.js
(async function () {
  var DRAFT = 'Five is on purpose: `retry.rs` stops after an hour, which is when the provider’s own backoff ends.';
  var draft = function (over) { return Object.assign({ bot: 'b-triage', name: 'Triage', at: Date.now() - 30e3 }, over); };
  var button = function (word, root) { return all('button', root).find(function (b) { return b.textContent.trim() === word; }); };
  var filled = function () { return all('.ca-teamasks .ca-btn--primary, .ca-prreview-box .ca-btn--primary').map(function (b) { return b.textContent.trim(); }).join(); };
  var first = Object.assign({}, window.teamAsks[0], { draft: draft({ text: DRAFT, note: 'I couldn’t open the provider’s status page.' }) });
  var ask = function (asks) { window.teamAsks = asks; return window.__pushSides(); };
  window.mockInvoke({ team_ask_reply: function (args) {
    window.teamAsks = window.teamAsks.filter(function (a) { return a.id !== args.id; });
    window.__pushSides();
    return null;
  } });
  ask([first, { id: 'q2', project: 'Northwind', from: 'Sam', text: 'Can this wait for the release?', at: Date.now() - 60e3, draft: draft({ holds: true }) }]);
  await waitFor(function () { return !!q('.ca-teamask-draft'); });
  check('the draft shows as it would be posted', q('.ca-teamask-draft .ca-teamask-text').textContent === DRAFT);
  check('its note is said to be yours alone', q('.ca-teamask-note').textContent.indexOf('Only for you: ') === 0);
  check('Post reply is the one filled button', filled() === 'Post reply', filled() || 'none');
  var second = all('.ca-teamask')[1];
  check('one the bot is still on says so', second.textContent.indexOf('Triage is drafting a reply') >= 0 && !!button('Answer', second));
  button('Edit').click();
  var box = q('.ca-prreview-box textarea');
  await waitFor(function () { return box.value === DRAFT; });
  check('Edit puts it in the box, for Comment to post', document.activeElement === box && filled() === 'Comment', filled() || 'none');
  type(box, '');
  await waitFor(function () { return filled() === 'Post reply'; });
  press(box, 'Enter', { metaKey: true, altKey: true });
  await waitFor(function () { return calls('team_ask_reply').length === 1; });
  var reply = sent('team_ask_reply')[0];
  check('Comment’s key posts the draft on the PR shown, with nothing written', reply.id === 'q1' && reply.text === DRAFT && String(reply.pr).split('#')[1] === String(window.askedPr), JSON.stringify(reply));
  await waitFor(function () { return !q('.ca-teamask-draft'); });
  check('it answers that question alone', all('.ca-teamask').length === 1 && calls('review_pr').length === 0);
  done();
})().catch(stopped);
