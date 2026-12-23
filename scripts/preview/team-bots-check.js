// @fixture-run: PREVIEW_INIT=scripts/preview/team-bots-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions Kestrel scripts/preview/team-bots-check.js
// A bot its owner lets the team ask is named with an @ as a teammate is, in a channel or a direct
// message with its owner's computer, never in a PR's discussion; the box says it answers in the
// thread, the post mentions only people, and its answer shows as the bot's.
(async function () {
  function button(word) {
    return all('.ca-team button, .ca-side .ca-nav').find(function (b) { return b.getAttribute('aria-label') === word || (b.querySelector('.ca-nav-label') || b).textContent.trim().indexOf(word) === 0; });
  }
  function type(box, text) {
    box.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, text);
    box.dispatchEvent(new Event('input', {bubbles: true}));
    box.setSelectionRange(text.length, text.length);
    box.dispatchEvent(new KeyboardEvent('keyup', {key: 'a', bubbles: true}));
  }
  function listed() { return all('.ca-team-main .ca-slash-row').map(function (r) { return r.textContent; }); }

  var answer = await waitFor('#ca-team-msg-ask .ca-team-replies');
  answer.click();
  var said = await waitFor(function () { return q('#ca-team-reply-answer'); });
  check('a bot’s answer is the bot’s, as its owner’s bot', said.querySelector('.ca-team-by strong').textContent === 'Triage' &&
    said.querySelector('.ca-team-by').textContent.includes('Sam’s bot') && said.querySelector('.ca-team-face.is-bot').textContent === '🦉');
  check('it names who asked', said.querySelector('p').textContent.indexOf('@You') === 0);
  check('the bot asked is picked out in the question', q('#ca-team-msg-ask strong.is-bot').textContent === '@Triage');

  var box = q('.ca-team-main textarea');
  type(box, 'Can @');
  await waitFor(function () { return listed().length > 0; });
  check('an @ in a channel lists the bots online computers offer with the people', listed().some(function (t) { return t.includes('@Triage') && t.includes('Sam’s bot'); }) &&
    listed().some(function (t) { return t.includes('@Deploys') && t.includes('Maya’s bot'); }) && listed().some(function (t) { return t.includes('@Sam'); }));
  type(box, 'Can @tri');
  (await waitFor(function () { return all('.ca-team-main .ca-slash-row').find(function (r) { return r.textContent.includes('Triage'); }); })).click();
  await waitFor(function () { return box.value.trim() === 'Can @Triage'; });
  type(box, 'Can @Triage and @Sam check the receipt?');
  await waitFor(function () { return q('.ca-team-main .ca-team-box [role=status]') && q('.ca-team-main .ca-team-box [role=status]').textContent.includes('Triage answers'); });
  check('the box says which bot answers, and where', q('.ca-team-main .ca-team-box [role=status]').textContent.includes('Triage answers in its thread'));
  q('.ca-team-main [aria-label="Send"]').click();
  await waitFor(function () { return window.teamPosted; });
  check('the post mentions only the people named', JSON.stringify(window.teamPosted.post.mention) === '["two"]' &&
    window.teamPosted.post.body.includes('@Triage'));

  button('Sam').click();
  await waitFor(function () { return q('.ca-team-main h2') && q('.ca-team-main h2').textContent === 'Sam'; });
  box = q('.ca-team-main textarea');
  type(box, 'Hey @');
  await waitFor(function () { return listed().length > 0; });
  check('a direct message lists only the bots of the two computers in it', listed().some(function (t) { return t.includes('@Triage'); }) &&
    !listed().some(function (t) { return t.includes('Deploys'); }));
  type(box, '');

  button('Back to list').click();
  (await waitFor(function () { return viewChoice('Mentions', 'Show'); })).click();
  q('.ca-viewmenu-btn').click();
  await waitFor(function () { return all('.ca-teamrow').some(function (b) { return b.textContent.includes('checkout_test'); }); });
  check('its answer is in your Mentions, under the bot’s name', all('.ca-teamrow').some(function (b) {
    return b.textContent.includes('checkout_test') && b.querySelector('.ca-lane-detail').textContent.indexOf('Triage: ') === 0;
  }));
  button('All').click();
  var row = await waitFor(function () { return all('.ca-teamrow').find(function (b) { return b.textContent.includes('Ready for a look'); }); });
  row.dispatchEvent(new MouseEvent('dblclick', {bubbles: true}));
  await waitFor(function () { return q('.ca-team-main .ca-team-heading') && q('.ca-team-main .ca-team-heading').textContent.includes('#84'); });
  box = q('.ca-team-main textarea');
  type(box, 'Ask @');
  await waitFor(function () { return listed().length > 0; });
  check('a PR’s discussion asks no bot', !listed().some(function (t) { return t.includes('bot'); }));
  done();
})().catch(stopped);
