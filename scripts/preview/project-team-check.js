// @fixture-run: PREVIEW_INIT=scripts/preview/project-team-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions Kestrel scripts/preview/project-team-check.js
// Two people share one project. Switching into a session, a DM and a channel never
// mixes their messages. Team posts and resolves are human actions only.
(async function () {
  function button(word) {
    return all('.ca-team button').find(function (b) { return b.textContent.trim().indexOf(word) === 0; });
  }
  await waitFor(function () { return button('Handle duplicate'); });
  check('one work list for two members', !!button('Check invoice') && !!button('Handle duplicate'));
  check('one PR', all('.ca-team-row').filter(function (b) { return b.textContent.includes('#84'); }).length === 1);
  button('Handle duplicate').click();
  await waitFor('.ca-team-transcript article');
  check('has session messages', q('.ca-team-messages').textContent.includes('retry case'));
  check('no DM in discussion', !q('.ca-team-messages').textContent.includes('lunch'));
  button('Comment').click();
  await waitFor('.ca-team-compose [aria-label="Cancel reply"]');
  var box = q('.ca-team textarea');
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'I can help.');
  box.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(function () { return !button('Send').disabled; });
  box.focus();
  var received = Object.assign({}, window.teamFixture.messages[0], { id: 'inbound' });
  window.teamFixture.messages.push(received);
  window.teamFixture.unread.push(received.id);
  await waitFor(function () { return window.teamRead; });
  check('reading a new reply keeps typing focus and text', document.activeElement === box && box.value === 'I can help.');
  await waitFor(function () { return !button('Send').disabled; });
  button('Send').click();
  await waitFor(function () { return q('.ca-team-messages').textContent.includes('I can help.'); });
  await waitFor(function () { return !box.value; });
  check('ready to type again after sending', document.activeElement === box);
  var posted = window.teamFixture.messages.at(-1).post;
  check('comment tied to turn, no agent command', posted.anchor === 'turn-one' && posted.topic.owner === 'two' && !calls('send').length);
  button('Sam').click();
  await waitFor(function () { return q('.ca-team-messages').textContent.includes('lunch'); });
  check('DM only', !q('.ca-team-messages').textContent.includes('retry'));
  button('# general').click();
  await waitFor(function () { return !q('.ca-team-messages').textContent.includes('lunch'); });
  check('no leaked text or reply', !q('.ca-team textarea').value && !q('.ca-team-compose [aria-label="Cancel reply"]'));
  done();
})().catch(stopped);
