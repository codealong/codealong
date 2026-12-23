// @fixture-run: PREVIEW_INIT=scripts/preview/team-pane-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-pane-check.js
// The conversation beside Team's Inbox: it shows what its row is, starts afresh for another team's,
// and a reply goes to the discussion its message is in.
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
  await shows('Does the retry need a test?');
  q('#ca-team-msg-pr-comment [aria-label="Reply"]').click();
  await waitFor('#ca-team-reply-pr-comment');
  var box = q('.ca-teampane textarea');
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'It has one');
  box.dispatchEvent(new Event('input', {bubbles: true}));
  (await waitFor('.ca-teampane [aria-label="Send"]:enabled')).click();
  var sent = await waitFor(function () { return window.paneWrites.find(function (w) { return w.change.kind === 'post'; }); });
  check('a reply on the linked PR goes to the PR’s discussion', sent.change.post.topic.kind === 'pull' && sent.change.post.topic.number === 84 && sent.change.post.reply === 'pr-comment');
  q('.ca-teampane .ca-panelback').click();
  await waitFor(function () { return q('#ca-team-msg-pr-comment'); });
  check('Back goes from its thread to the PR', q('.ca-teampane h2').textContent.includes('#84'));
  q('.ca-teampane .ca-panelback').click();
  await shows('The retry change is up');
  check('and from the PR to the channel', q('.ca-teampane h2').textContent === 'general');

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
