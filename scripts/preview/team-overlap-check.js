// @fixture-run: PREVIEW_INIT=scripts/preview/team-overlap-init.js PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/team-overlap-check.js
// @fixture-run: PREVIEW_INIT=scripts/preview/team-overlap-init.js PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/team-overlap-check.js
// A teammate on the same work as you (Sam, team-overlap-init.js). In the quick panel: the start's
// row leads with who may be on it, ⏎ still starts, and a row looks at Sam's session in the main
// window with what you typed kept. In the main window: a bot's post shows Sam's session as a chip
// beside yours; Message starts a direct message to Sam that names both, linked and not sent; the
// chip shows the session in Sessions; and Sharing lists what bots start by title only once ticked.
(async function () {
  function reveal(r) { window.__emit('reveal', r); }
  function titled(sel, word) { return all(sel).find(function (b) { return b.textContent.trim().indexOf(word) === 0; }); }

  await waitFor(function () { return q('.ca-quick-input textarea') || q('.ca-side'); });
  if (q('.ca-quick-input textarea')) {
    var box = await waitFor('.ca-quick-input textarea');
    await waitFor(function () { return all('.ca-quick-row').length > 0; });
    // The panel clears its box as it opens, however late that comes on a busy Mac.
    var lookRow = function () { return all('.ca-quick-row').find(function (r) { return r.textContent.includes('Look at Sam'); }); };
    var look = await until(function () {
      if (!box.value) type(box, 'Add backoff between retries of a failed charge');
      return lookRow();
    }, 30000, 'the row for Sam’s session');
    check('a row looks at the teammate’s session', /Look at Sam Reyes’s “Back off between failed charges”/.test(look.textContent) && /app · charge-backoff/.test(look.textContent), look.textContent);
    var start = q('.ca-quick-compose');
    check('the start says who may be on it', /Sam Reyes’s “Back off between failed charges” \(app\) may already be doing this/.test(start.textContent), start.textContent);
    check('⏎ still starts', start.classList.contains('is-active'));
    check('it’s the first suggestion', /⌘\s*1/.test(look.textContent), look.textContent);
    key(window, { key: '1', code: 'Digit1', metaKey: true });
    await waitFor(function () { return calls('show_main').length > 0; });
    var shown = calls('show_main').pop()[1].reveal;
    check('it’s shown in the main window', shown.kind === 'teammate' && shown.key === window.teamOverlap.key && shown.project === 'Northwind' && shown.message === undefined, JSON.stringify(shown));
    check('what you typed is kept, and nothing started', box.value.indexOf('Add backoff') === 0 && calls('start_from_quick').length === 0);
    type(box, 'Tidy the release notes before Friday');
    await waitFor(function () { return !lookRow(); });
    check('other work names nobody', !/may already be/.test(q('.ca-quick-compose').textContent));
    return done();
  }

  // The bot's post.
  await waitFor('.ca-lane');
  reveal({ kind: 'bot', id: 'b-sec' });
  var one = await waitFor('.ca-botteam-one');
  check('a bot’s post shows whose session it is', /Sam Reyes · Back off between failed charges/.test(one.textContent), one.textContent);
  titled('.ca-botteam-one button', 'Message Sam').click();
  await waitFor(function () { return calls('show_main').length > 0; });
  var asked = calls('show_main').pop()[1].reveal;
  check('Message asks the main window for one that names both', asked.message === 'Is your session “Back off between failed charges” the same work as my “Retry failed charges with backoff”?', JSON.stringify(asked));
  // From another project's sessions: its team is read only once it's picked, and not at once.
  reveal({ kind: 'worktree', laneId: '/Users/me/projects/kestrel-site' });
  await waitFor(function () { return localStorage.getItem('codealong.project') === 'Kestrel'; }, 5000, 'Kestrel picked');
  await wait(300);
  reveal(asked);
  var write = await waitFor(function () { var t = q('.ca-team-main textarea'); return t && t.value ? t : null; });
  check('it’s a direct message to Sam, in the box to change', q('.ca-team-main h2').textContent === 'Sam Reyes' && write.value === asked.message, write.value);
  check('with the session linked', /Back off between failed charges/.test(q('.ca-team-main .ca-team-box').textContent), q('.ca-team-main .ca-team-box').textContent);
  check('and nothing is sent by itself', !(window.teamChanges || []).some(function (c) { return c.kind === 'direct' || c.kind === 'directAll' || c.kind === 'post'; }));

  // The same ask again keeps what you changed.
  type(write, write.value + ' No rush.');
  reveal(asked);
  await wait(400);
  check('asked again, what you wrote stays', q('.ca-team-main textarea').value === asked.message + ' No rush.', q('.ca-team-main textarea').value);

  reveal({ kind: 'teammate', key: window.teamOverlap.key, project: 'Northwind' });
  await waitFor(function () { var t = q('.ca-sessinsp-title'); return t && /Back off between failed charges/.test(t.textContent); });
  check('the chip’s way shows the session in Sessions', true);

  // Sharing.
  reveal({ kind: 'view', view: 'team' });
  (await waitFor(function () { return q('button[aria-label="Team settings"]') || titled('.ca-team button', 'Team settings'); })).click();
  (await waitFor(function () { return titled('.ca-team-settings [role=tab]', 'Sharing'); })).click();
  var sharing = await waitFor('#ca-team-options-sharing:not([hidden])');
  var bots = all('.is-amount', sharing).find(function (r) { return r.querySelector('span').textContent === 'Bots'; });
  var opt = all('[role=radio]', bots).find(function (b) { return b.textContent === 'Titles'; });
  check('listing bots by title is yours to turn on', opt.getAttribute('aria-checked') === 'false');
  opt.click();
  var seen = function (word) { return all('.ca-share-row', sharing).find(function (r) { return r.textContent.includes(word); }); };
  await waitFor(function () { return seen('Rotate the staging API keys'); });
  check('what teammates see says which go by title only', /Title only/.test(seen('Rotate the staging API keys').textContent) && !/Title only/.test(seen('Fix the invoice totals').textContent), sharing.textContent);
  (await waitFor(function () { var b = titled('#ca-team-options-sharing button', 'Update sharing'); return b && !b.disabled && b; })).click();
  await waitFor(function () { return (window.teamChanges || []).some(function (c) { return c.kind === 'publish'; }); });
  var saved = window.teamChanges.find(function (c) { return c.kind === 'publish'; }).options;
  check('and sharing it saves the choice beside the rest', saved.bots === 'titles' && saved.conversations === true && saved.helpers === true, JSON.stringify(saved));
  done();
})().catch(stopped);
