// Checks asking a bot the team shares in its channel (TeamThread.tsx, teamMentions.ts `sharedBots`):
// an @ lists it for everyone, saying whether your copy answers; naming one you have no copy of
// sends nothing, says so and offers Add, keeping what you wrote; one you have goes; and a copy's
// answer says whose copy it is, with what it added to team memory under it.
// @fixture-run: PREVIEW_INIT=scripts/preview/shared-bots-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/shared-bots-ask-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/shared-bots-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/shared-bots-ask-check.js
(function () {
  var words = function (el) { return (el || {}).textContent || ''; };
  var nav = function (label) { return all('.ca-side .ca-nav').find(function (b) { return words(q('.ca-nav-label', b)) === label; }); };
  var type = function (box, text) {
    box.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, text);
    box.dispatchEvent(new Event('input', { bubbles: true }));
    box.setSelectionRange(text.length, text.length);
    box.dispatchEvent(new KeyboardEvent('keyup', { key: 'a', bubbles: true }));
  };
  var listed = function () { return all('.ca-team-main .ca-slash-row').map(words); };
  var posted = function () { return window.sharedAsked.filter(function (a) { return a.kind === 'post'; }); };
  (async function () {
    try {
      (await until(function () { return nav('general'); }, 20000, 'the channel')).click();
      (await until(function () { return q('.ca-team-main .ca-team-replies'); }, 10000, 'the thread’s replies')).click();
      var answer = await until(function () { return q('#ca-team-reply-answer'); }, 5000, 'the answer');
      check('a copy’s answer says whose copy it is', /Security obligations/.test(words(q('.ca-team-by', answer))) && /Sam’s copy/.test(words(q('.ca-team-by', answer))), words(q('.ca-team-by', answer)));
      var learned = await until(function () { return q('.ca-teambot-learned', answer); }, 8000, 'what it learned');
      check('what it added to team memory is under it', /Added to team memory/.test(words(learned)) && /build tools/.test(words(learned)), words(learned));

      var box = q('.ca-team-main textarea');
      type(box, 'Hey @');
      await until(function () { return listed().length > 0; }, 5000, 'who an @ names');
      check('an @ lists the team’s bots for everyone, and whether your copy answers', listed().some(function (t) { return /Security obligations/.test(t) && /Your copy answers/.test(t); }) && listed().some(function (t) { return /Release notes/.test(t) && /add your copy first/.test(t); }), listed().join(' | '));
      type(box, '@Release notes what changed this week?');
      var why = await until(function () { return q('.ca-team-addcopy'); }, 5000, 'why it can’t go');
      check('naming one you have no copy of sends nothing', /no copy of Release notes yet, so nothing is sent/.test(words(why)) && q('.ca-team-main [aria-label="Send"]').disabled, words(why));
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
      await wait(300);
      check('nor does ⏎', posted().length === 0);
      q('button', why).click();
      await until(function () { return words(q('.ca-botdlg h2')) === 'Add a team bot'; }, 5000, 'Add');
      all('.ca-botdlg button').find(function (b) { return b.textContent.trim() === 'Add your copy'; }).click();
      await until(function () { return !q('.ca-botdlg') && !q('.ca-team-addcopy'); }, 10000, 'the copy added');
      box = q('.ca-team-main textarea');
      check('what you wrote is still there', box.value === '@Release notes what changed this week?', box.value);
      q('.ca-team-main [aria-label="Send"]').click();
      await until(function () { return posted().length === 1; }, 5000, 'the message sent');
      check('with a copy, it goes', /@Release notes/.test(posted()[0].post.body));
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
