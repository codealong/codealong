// Checks a bot the team shares (teamBots.ts, BotTeam.tsx): the sidebar marks yours, and lists the
// team's you have no copy of, to add; its settings start with everyone's instructions, then your
// copy's own; Team says who has a copy; Team memory is added to and taken from. Adding one sends
// where yours works. A change someone made waits for you to take it. Sharing stopped, the same tab
// shares it again, with what only fits you moved to your copy. In a team's channel:
// shared-bots-ask-check.js.
// @fixture-run: PREVIEW_INIT=scripts/preview/shared-bots-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/shared-bots-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/shared-bots-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/shared-bots-check.js
(function () {
  var words = function (el) { return (el || {}).textContent || ''; };
  var side = function (name) { return all('.ca-sidebot').find(function (b) { return words(q('.ca-nav-label', b)) === name; }); };
  var button = function (root, text) { return all('button', root).find(function (b) { return b.textContent.trim() === text; }); };
  var tab = function (name) { return all('.ca-botdlg [role=tab]').find(function (t) { return words(t).indexOf(name) === 0; }); };
  var last = function (what) { return window.sharedAsked.filter(function (a) { return a.op === what; }).pop(); };
  var type = function (box, text) {
    box.focus();
    var of = box.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(of.prototype, 'value').set.call(box, text);
    box.dispatchEvent(new Event('input', { bubbles: true }));
  };
  say('shared bots check: waiting for the bots');
  (async function () {
    try {
      var notes = await until(function () { return side('Release notes'); }, 20000, 'the team’s bot in the sidebar');
      var sec = await until(function () { return side('Security obligations'); }, 5000, 'your copy in the sidebar');
      check('yours says it’s shared', /shared with the team/.test(sec.getAttribute('aria-label')) && !!q('.ca-sidebot-shared', sec), sec.getAttribute('aria-label'));
      check('the team’s one you haven’t added offers Add', words(q('.ca-sidebot-addword', notes)) === 'Add' && notes.title === 'Shared by Sam · Maya has a copy too', notes.title);

      notes.click();
      await until(function () { return words(q('.ca-botdlg h2')) === 'Add a team bot'; }, 5000, 'its page');
      check('what everyone’s copy is told is there to read, not to change', q('[aria-label="Shared instructions"]').readOnly && /release notes/.test(q('[aria-label="Shared instructions"]').value));
      check('it’s lit in the sidebar', side('Release notes').classList.contains('is-active'));
      tab('Team memory').click();
      await until(function () { return /downloads/.test(words(q('.ca-teambot'))); }, 3000, 'what its copies know');
      check('nothing of its memory changes before you have a copy', !q('.ca-teambot-add') && !q('[aria-label="Remove for everyone"]'));
      tab('Settings').click();
      button(q('.ca-botdlg'), 'Add your copy').click();
      await until(function () { return last('add'); }, 5000, 'the copy asked for');
      check('it’s the team’s bot, in its project’s checkout', last('add').id === 'a1b2'.repeat(16) && last('add').room === 'room' && !!last('add').bot.folder, JSON.stringify(last('add')));
      check('and asks before it changes anything', last('add').bot.asksFirst === true);
      await until(function () { return !side('Release notes'); }, 5000, 'nothing left to add');

      rightClick(side('Security obligations'));
      menuItem('Edit bot…')();
      await until(function () { return words(q('.ca-botdlg h2')) === 'Bot settings'; }, 5000, 'its settings');
      check('its settings start with everyone’s instructions, yours to change', !q('[aria-label="Shared instructions"]').readOnly && /triage new advisories/.test(q('[aria-label="Shared instructions"]').value));
      check('and your additions are apart', /Keep answers to me short/.test(q('[aria-label="What you add to its instructions"]').value));
      tab('Team').click();
      await until(function () { return q('[aria-label="Who has a copy"]'); }, 3000, 'who has a copy');
      var people = all('[aria-label="Who has a copy"] [role=listitem]').map(words);
      check('Team says who has a copy', people.length === 3 && /You.*Shared it.*up to date/.test(people[0]) && /Sam.*Added it/.test(people[1]) && /Maya.*Hasn’t added it/.test(people[2]), people.join(' | '));
      tab('Team memory').click();
      var box = await until(function () { return q('.ca-teambot-add input'); }, 3000, 'team memory');
      check('Team memory says whose copy learned what, and where', /Sam’s copy · #general/.test(words(q('.ca-teambot'))) && /Sam · Written by hand/.test(words(q('.ca-teambot'))));
      type(box, 'Advisories come in on Mondays.');
      button(q('.ca-teambot'), 'Add').click();
      await until(function () { return /Advisories come in on Mondays/.test(words(q('[aria-label="Team memory"]'))); }, 5000, 'what you added');
      q('[aria-label="Team memory"] [aria-label="Remove for everyone"]').click();
      await until(function () { return !/Advisories come in on Mondays/.test(words(q('[aria-label="Team memory"]'))); }, 5000, 'it removed');
      check('what you add goes to the bot, and can be taken back', last('know').id === 'd5ec'.repeat(16) && last('forget').entry === 'new');

      window.samChanges();
      await until(function () { return q('.ca-sidebot-shared.is-changed', side('Security obligations')); }, 15000, 'the change marked in the sidebar');
      tab('Settings').click();
      var review = await until(function () { return q('.ca-teambot-review'); }, 5000, 'the change to take');
      check('a change waits for you, saying whose it is and what it is', /Sam changed the shared instructions/.test(words(review)) && /You may open a PR for a patch release/.test(words(q('.ca-teambot-diff .is-new', review))) && !q('.ca-teambot-diff .is-old', review), words(review));
      check('until then everyone’s instructions aren’t yours to change', q('[aria-label="Shared instructions"]').readOnly);
      button(review, 'Accept').click();
      await until(function () { return !q('.ca-teambot-review') && /patch release/.test(q('[aria-label="Shared instructions"]').value); }, 5000, 'it taken');
      check('taken, your copy goes by it', last('settle').accept === true && last('settle').version === 'v2');

      tab('Team').click();
      button(await until(function () { return q('.ca-teambot-head .ca-linkbtn') && q('.ca-teambot'); }, 3000, 'Stop sharing'), 'Stop sharing…').click();
      button(await until(function () { return all('.ca-dialog').find(function (d) { return /Stop sharing Security obligations\?/.test(words(d)); }); }, 3000, 'what it asks'), 'Stop sharing').click();
      var form = await until(function () { return q('.ca-teambot-split'); }, 5000, 'the form that shares it');
      check('no longer shared, its Team tab shares it again', !!form && !!last('stop'));
      var text = q('.ca-teambot-field textarea');
      type(text, 'You triage advisories. Work from /Users/me/projects/northwind-api and tell Alex what is due.');
      await until(function () { return all('.ca-teambot-fits mark').length === 2; }, 3000, 'what only fits you');
      check('what only fits you is pointed out', all('.ca-teambot-fits mark').map(words).join(' ') === '/Users/me/projects/northwind-api Alex', words(q('.ca-teambot-fits')));
      button(q('.ca-teambot'), 'Move them to your copy').click();
      await until(function () { return text.value === 'You triage advisories.'; }, 3000, 'it moved');
      var notes2 = all('.ca-teambot-notes [role=checkbox], .ca-teambot-notes input');
      check('no note of its is ticked for you', notes2.length > 0 && !all('.ca-teambot-notes [aria-checked=true], .ca-teambot-notes input:checked').length);
      button(q('.ca-teambot'), 'Share with Northwind’s team').click();
      await until(function () { return q('[aria-label="Who has a copy"]'); }, 5000, 'it shared');
      check('what’s shared is what’s left, the rest stays with your copy', last('share').room === 'room' && last('share').prompt === 'You triage advisories.' && /northwind-api and tell Alex/.test(last('share').own) && last('share').memory.length === 0, JSON.stringify(last('share')));
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
