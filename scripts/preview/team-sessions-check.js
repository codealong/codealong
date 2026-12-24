// @fixture-run: PREVIEW_EMBLEMS=drawn PREVIEW_INIT=scripts/preview/team-sessions-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-sessions-check.js
// Teammates' sessions are rows like yours with their name on a badge, listed only once picked
// (Mine is where it starts), and open in the session's own panel, read only, its box writing a
// comment for the team. Comments show in the conversation, yours on your own sessions too.
(async function () {
  function pick(word) { all('.ca-session-people button').find(function (b) { return b.textContent === word; }).click(); }
  function pressed() { return all('.ca-session-people button[aria-pressed=true]').map(function (b) { return b.textContent; }).join(','); }
  function badges() { return all('.ca-lane .ca-devbadge.is-teammate').map(function (b) { return b.textContent; }); }
  function own() { return all('.ca-lane.is-agent').filter(function (r) { return !r.querySelector('.ca-devbadge.is-teammate'); }).length; }
  // A row is selected as the button goes down; it comes up again, or React takes it as held.
  function choose(row) {
    row.dispatchEvent(new MouseEvent('mousedown', {bubbles: true, button: 0}));
    row.dispatchEvent(new MouseEvent('mouseup', {bubbles: true, button: 0}));
  }
  function type(box, text) {
    box.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, text);
    box.dispatchEvent(new Event('input', {bubbles: true}));
    box.dispatchEvent(new KeyboardEvent('keyup', {key: 'a', bubbles: true}));
  }

  await waitFor('.ca-session-people');
  await waitFor(function () { return own() > 0; });
  check('Mine is where it starts, with no teammate’s session', pressed() === 'Mine' && badges().length === 0);

  pick('Sam');
  await waitFor(function () { return badges().length === 1; });
  check('a teammate’s session is a row like yours, with their name on its badge', badges()[0] === 'Sam' && own() > 0 && !q('.ca-shared-row'));
  var sam = all('.ca-lane.is-agent').find(function (r) { return r.querySelector('.ca-devbadge.is-teammate'); });
  check('their helper waits under its session, on its chip', sam.textContent.includes('Review account setup') && !all('.ca-lane').some(function (r) { return r.textContent.includes('Check sign-in'); }));
  check('nothing of theirs waits on you', !all('.ca-lane.is-agent').some(function (r) { return r.querySelector('.ca-devbadge.is-teammate') && (r.classList.contains('is-needs') || r.classList.contains('is-unread')); }));

  pick('Mine');
  await waitFor(function () { return own() === 0 && badges().length === 1; });
  check('leaving yours out lists theirs alone', pressed() === 'Sam');
  pick('All');
  await waitFor(function () { return badges().length === 2 && own() > 0; });
  check('All lists yours and every teammate’s', badges().sort().join() === 'Maya,Sam');
  function emblem(title) {
    return all('.ca-lane.is-agent').find(function (r) { return r.textContent.includes(title); }).querySelector('.ca-emblem');
  }
  await waitFor(function () { return emblem('Review account setup').naturalWidth === 64; }, null, 'the picture beside Sam’s session');
  check('theirs show their emblems, a picture or an emoji, as yours do', /spool\.png$/.test(emblem('Review account setup').getAttribute('src')) && emblem('Verify invoice totals').textContent === '🧾');
  check('listing them reads the conversation of none but one shown', window.teamReads.every(function (r) { return !q('.ca-lane.is-selected') || r.key !== 'team:Kestrel:laptop:helper'; }));

  function seenMaya() { return window.teamPosts.some(function (w) { return w.change.kind === 'seen' && w.change.ids.indexOf('mc1') >= 0; }); }
  check('a comment isn’t read before it’s shown', !seenMaya());
  choose(all('.ca-lane.is-agent').find(function (r) { return r.textContent.includes('Verify invoice totals'); }));
  await waitFor(function () { return q('.ca-sessinsp .ca-thread.is-fallback .ca-comment'); });
  check('without its conversation, its comments still show', q('.ca-sessinsp .ca-comment').textContent.includes('ledger'));
  await waitFor(seenMaya, null, 'the comment shown marked read');
  check('and the one shown is read', seenMaya());

  choose(all('.ca-lane.is-agent').find(function (r) { return r.textContent.includes('Review account setup'); }));
  var read = await waitFor(function () { return window.teamReads.find(function (r) { return r.key === 'team:Kestrel:laptop:s'; }); }, null, 'the conversation asked for its page');
  check('its conversation is read by its team key', !!read);
  await waitFor(function () { return q('.ca-sessinsp .ca-thread') && q('.ca-sessinsp .ca-thread').textContent.includes('account flow is wired up'); });
  check('the panel is the session’s own, with their name where Open in goes', !!q('.ca-sessinsp-tools .ca-devbadge.is-teammate') && !all('.ca-sessinsp-tools button').some(function (b) { return /^Open/.test(b.textContent); }));
  // Its emoji, shown when the picture doesn't load, has the same tooltip.
  var beside = function () { return q('.ca-sessinsp .ca-panelhead-mark > .ca-emblem'); };
  await waitFor(function () { return beside()?.naturalWidth === 64; }, null, 'the picture beside its title');
  check('and their emblem beside its title', beside().title === 'spool');
  check('their prompt says whose it is', q('.ca-sessinsp .ca-thread').textContent.includes('Sam'));
  check('a comment shows in the conversation', !!q('.ca-sessinsp .ca-comment') && q('.ca-sessinsp .ca-comment').textContent.includes('invite step'));
  check('nothing to send its agent', !all('.ca-sessinsp textarea').some(function (t) { return /^Message to/.test(t.getAttribute('aria-label') || ''); }));

  var box = await waitFor('.ca-composer.is-comment textarea');
  check('its box writes a comment for the team', !!q('.ca-composer.is-comment .ca-comment-for') && q('.ca-composer.is-comment .ca-comment-for').textContent.includes('not Sam’s agent'));
  type(box, 'Can you look at this @sa');
  (await waitFor('.ca-slash.is-names .ca-slash-row')).click();
  await waitFor(function () { return box.value.trim() === 'Can you look at this @Sam'; });
  q('.ca-composer.is-comment [aria-label=Comment]').click();
  var sent = await waitFor(function () { return window.teamPosts.find(function (w) { return w.change.kind === 'post'; }); });
  check('a comment goes to that publisher’s session and tells the one named', sent.change.post.topic.owner === 'laptop' && sent.change.post.topic.id === 's' && sent.change.post.mention.join() === 'sam');
  await waitFor(function () { return box.value === ''; });

  // From Team, where what's said about it led: listed again once picked, with Sam picked too.
  pick('Mine');
  await waitFor(function () { return pressed() === 'Mine' && badges().length === 0; });
  // Working folded away, where Sam's session goes once it's listed.
  all('.ca-bay').find(function (b) { return b.textContent.indexOf('Working') === 0; }).querySelector('button').click();
  await waitFor(function () { return all('.ca-bay.is-folded').some(function (b) { return b.textContent.indexOf('Working') === 0; }); });
  all('.ca-side .ca-nav').find(function (b) { return b.querySelector('.ca-nav-label')?.textContent === 'Team'; }).click();
  (await waitFor('.ca-teamrow')).dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true, button: 0}));
  await waitFor('.ca-teampane .ca-team-messages');
  check('a session’s discussion shows beside Team’s list', !!actionIn(q('.ca-teampane .ca-panelhead'), 'Open session'));
  actionIn(q('.ca-teampane .ca-panelhead'), 'Open session').click();
  await waitFor(function () { return pressed() === 'Mine,Sam'; });
  await waitFor('.ca-lane.is-selected .ca-devbadge.is-teammate');
  check('Team opens a session’s discussion in Sessions, its person listed and it picked', !q('.ca-team-transcript') && !!q('.ca-sessinsp .ca-comment'));
  check('its folded section opens for it', !all('.ca-bay.is-folded').some(function (b) { return b.textContent.indexOf('Working') === 0; }));

  // One of yours: someone named in your box is offered a comment instead.
  window.__emit('reveal', window.mineTarget);
  var prompt = await waitFor(function () { return all('.ca-composer-field textarea').find(function (t) { return /^Message to/.test(t.getAttribute('aria-label') || ''); }); });
  type(prompt, '@Maya look at this');
  var share = await waitFor(function () { return all('.ca-composer button').find(function (b) { return b.textContent.includes('Comment for the team'); }); });
  var before = window.teamPosts.length;
  share.click();
  // Typed while it posts: what went is cleared, this isn't.
  type(prompt, '@Maya look at this, and the totals');
  var mine = await waitFor(function () { return window.teamPosts.length > before && window.teamPosts[window.teamPosts.length - 1]; });
  check('naming a teammate in your box posts it as a comment on your session, not to its agent', mine.change.post.topic.owner === 'me' && mine.change.post.body === '@Maya look at this');
  await wait(800);
  check('what was typed while it posted stays in the box', prompt.value === '@Maya look at this, and the totals');
  done();
})().catch(stopped);
