// @fixture-run: PREVIEW_INIT=scripts/preview/team-inbox-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-inbox-check.js
(async function () {
  function button(text, within) {
    return all((within || '') + ' button').find(function (b) {
      return b.getAttribute('aria-label') === text || (b.querySelector('.ca-nav-label') || b).textContent.trim() === text;
    });
  }
  function results(n) { return waitFor(function () {return all('.ca-team-inbox .ca-teamrow').length === n;}); }
  function row(text) { return all('.ca-team-inbox .ca-teamrow').find(function (b) {return b.textContent.includes(text);}); }
  function enter(el, value) {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', {bubbles: true}));
  }
  // A row is picked as a list's is, on the press.
  function pickRow(el) { el.dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true, button: 0})); }
  // Its project and what it shows are in View, over the list.
  function view(words) { return waitFor(function () { return viewChoice(words, 'Show'); }).then(function (b) { b.click(); return closeView(); }); }
  function closeView() { if (q('.ca-viewmenu-pop')) q('.ca-viewmenu-btn').click(); return waitFor(function () { return !q('.ca-viewmenu-pop'); }); }
  function team(name) {
    if (!q('.ca-viewmenu-pop')) q('.ca-viewmenu-btn').click();
    return waitFor('.ca-viewmenu-pop select').then(function (el) { el.value = name; el.dispatchEvent(new Event('change', {bubbles: true})); return closeView(); });
  }
  function badge() { var b = button('Team').querySelector('.ca-nav-badge'); return b ? Number(b.textContent) : 0; }
  function unread() { return all('.ca-team-main .ca-barchoices button').find(function (b) { return /^Unread/.test(b.textContent); }); }
  await results(8);
  check('project teams grouped below Team', all('.ca-team-fold').length === 2 && !!q('.ca-win-bar-end .ca-barplace'));
  check('newest conversation per room', row('fresh account') === q('.ca-teamrow') && !row('setup flow'));
  check('aggregating leaves unread alone and has no presence', !window.inboxWrites.length && !window.inboxReads.some(function (r) {return r.presence;}));
  check('Unread counts them', unread().textContent === 'Unread 4', unread().textContent);
  unread().click(); await results(4);
  await view('Mentions'); await results(2);
  check('mentions across teams', !!row('onboarding') && !!row('receipt'));
  button('All', '.ca-team-main .ca-barchoices').click(); await results(8);
  await team('Kestrel');
  await results(4);
  check('Mark all read is there while something is', !!button('Mark all read'));
  pickRow(row('fresh account'));
  await waitFor('.ca-teampane textarea');
  check('a thread shows beside the list', q('.ca-teampane').textContent.includes('fresh account') && q('.ca-teampane-head .ca-team-project').textContent.includes('Kestrel') && row('fresh account').classList.contains('is-selected'));
  await waitFor(function () {return window.inboxWrites.some(function (w) {return w.change.kind === 'seen';});});
  check('opening a thread only reads in its team', window.inboxWrites.every(function (w) {return w.room === 'bird' && w.change.ids.join() === 'answer';}));
  check('presence names the selected room', window.inboxReads.some(function (r) {return r.presence && r.room === 'bird';}) &&
    !window.inboxReads.some(function (r) {return r.presence && r.room !== 'bird';}));
  check('global project stays put', q('.ca-projswitch-btn').textContent.includes('All projects'));
  check('once read it stays in the list, and the sidebar’s Team row stays lit', await waitFor(function () { return !row('fresh account').classList.contains('is-unread'); }) && all('.ca-team-inbox .ca-teamrow').length === 4 && !q('.ca-team-chat.is-active'));
  // ⌘] goes to the next unread one, and the arrows through the list.
  key(document.body, {key: ']', code: 'BracketRight', metaKey: true});
  await waitFor(function () { return row('onboarding guide').classList.contains('is-selected'); });
  check('Next goes to the next unread', q('.ca-teampane').textContent.includes('onboarding guide'));
  var list = q('.ca-teamrows');
  list.focus();
  key(list, {key: 'ArrowUp'});
  await waitFor(function () { return row('fresh account').classList.contains('is-selected'); });
  check('↑ goes back up the list', q('.ca-teampane').textContent.includes('fresh account'));
  button('Team settings').click();
  await waitFor('.ca-team-settings .ca-tabs');
  check('settings leave both panes in place', !!q('.ca-teampane textarea') && q('.ca-team-settings .ca-dialog-head').textContent.includes('Kestrel'));
  button('Sharing', '.ca-team-settings').click();
  await waitFor('#ca-team-options-sharing:not([hidden])');
  check('sharing says what teammates see, with nothing to approve', !!q('.ca-team-settings .ca-share-seen') && !button('Update sharing', '.ca-team-settings') && !button('Share with this team', '.ca-team-settings'));
  button('Close', '.ca-team-settings').click();
  key(list, {key: 'Escape'});
  await waitFor(function () { return !q('.ca-teampane'); });
  await results(4);
  check('putting it away keeps the filter', q('.ca-viewmenu-btn').textContent.includes('Kestrel'));
  await team('');
  await results(8);
  await view('Direct'); await results(2);
  pickRow(row('Mac mini'));
  await waitFor('.ca-teampane');
  button('Save', '.ca-teampane').click();
  await view('Saved'); await results(1);
  check('saving a shared id is local to one room', !!row('Mac mini'));
  await view('Direct'); await results(2);
  row('Mac mini').dispatchEvent(new MouseEvent('dblclick', {bubbles: true}));
  var box = await waitFor('.ca-team-main textarea');
  enter(box, 'Northwind draft');
  button('Back to list').click(); await results(2);
  row('mobile changes').dispatchEvent(new MouseEvent('dblclick', {bubbles: true}));
  box = await waitFor('.ca-team-main textarea');
  check('same person in different rooms has separate drafts', box.value === '' && box.getAttribute('aria-placeholder').includes('Kestrel'));
  enter(box, 'For Kestrel @Sam @Maya');
  (await waitFor('.ca-team-box [aria-label="Send"]:enabled')).click();
  var sent = await waitFor(function () { return window.inboxWrites.find(function (r) {return r.change.kind === 'direct';}); });
  check('only the DM recipient can be mentioned', sent.change.post.mention.join() === 'sam');
  check('DM stays with the source room', sent.project === 'Kestrel' && sent.room === 'bird' && sent.change.post.topic.to === 'sam');
  button('Back to list').click(); await results(2);
  row('Mac mini').dispatchEvent(new MouseEvent('dblclick', {bubbles: true}));
  box = await waitFor('.ca-team-main textarea');
  check('draft restored', box.value === 'Northwind draft');
  check('no separate work list in the rollup', !button('Shared work'));
  // Threads is a tab on Team's own page, which Back to list goes to from a conversation.
  button('Back to list').click();
  (await waitFor(function () { return button('Threads', '.ca-team-tabs'); })).click(); await results(1);
  check('thread rollup names its first message, and its team', row('fresh account').textContent.includes('setup flow') && row('fresh account').querySelector('.ca-team-project').title === 'Kestrel');
  // ← → go through the tabs, as any tab bar's, and the one reached keeps its round ends in the ring.
  function reached(text) { return waitFor(function () { var on = document.activeElement; return on.closest('.ca-team-tabs') && on.textContent === text && on.getAttribute('aria-selected') === 'true' && on; }); }
  button('Threads', '.ca-team-tabs').focus();
  key(document.activeElement, {key: 'ArrowLeft'});
  var inbox = await reached('Inbox');
  check('← goes to Inbox, its ring as round as it is', inbox.matches(':focus-visible') && getComputedStyle(inbox).borderRadius === getComputedStyle(button('Threads', '.ca-team-tabs')).borderRadius, getComputedStyle(inbox).borderRadius);
  key(inbox, {key: 'ArrowRight'});
  await reached('Threads'); await results(1);
  button('Search messages').click();
  var query = await waitFor('.ca-team-picker input');
  enter(query, 'setup flow');
  await waitFor(function () {return all('.ca-team-picker .ca-teamrow').length === 1;});
  check('search reaches older messages', q('.ca-team-picker .ca-teamrow').textContent.includes('setup flow'));
  // The field keeps the keyboard: the arrows light a result and Enter opens it.
  enter(query, 'the');
  await waitFor(function () {return all('.ca-team-picker .ca-teamrow').length > 1 && q('.ca-team-picker .ca-teamrow').classList.contains('is-selected');});
  key(query, {key: 'ArrowDown'});
  var second = await waitFor(function () {return all('.ca-team-picker .ca-teamrow')[1].classList.contains('is-selected') && all('.ca-team-picker .ca-teamrow')[1];});
  check('↓ lights the next result', query.getAttribute('aria-activedescendant') === second.id);
  var words = second.querySelector('.ca-lane-detail').textContent.replace(/^[^:]*: /, '');
  key(query, {key: 'Enter'});
  await waitFor(function () {return !q('.ca-team-picker') && q('.ca-team-main .ca-team-messages');});
  check('Enter opens it', q('.ca-team-layout').textContent.includes(words));
  button('Back to list').click();
  (await waitFor(function () { return button('Threads', '.ca-team-tabs'); })).click();
  await results(1);
  button('Kestrel team settings').click();
  await waitFor('.ca-team-settings');
  button('Computers', '.ca-team-settings').click();
  await waitFor('#ca-team-options-computers:not([hidden])');
  check('project menu opens linked devices', !!q('#ca-team-options-computers .ca-team-people'));
  button('Close', '.ca-team-settings').click();
  button('New message').click();
  await waitFor('.ca-team-destinations');
  check('explicit destinations by project', all('.ca-team-destinations').length === 2);
  button('Close', '.ca-team-picker').click();
  button('New channel in Northwind').click();
  enter(await waitFor('.ca-team-picker input[aria-label="New channel"]'), 'general');
  (await waitFor('.ca-team-picker button[type="submit"]:enabled')).click();
  var error = await waitFor('.ca-team-picker [role="alert"]');
  check('shows a failed action in the dialog', error.textContent.includes('Channel already exists'));
  button('Close', '.ca-team-picker').click();
  button('Inbox', '.ca-team-tabs').click(); await results(2);
  check('leaving the dialog clears the error', !q('.ca-team [role="alert"]'));
  button('All', '.ca-team-main .ca-barchoices').click(); await results(8);
  var previousBadge = badge();
  window.addTeamWithoutCheckout();
  button('Start or join a team').click();
  await waitFor('.ca-team-picker');
  check('only unshared projects available', !!button('Atlas', '.ca-team-picker') && !button('Northwind', '.ca-team-picker'));
  button('Atlas', '.ca-team-picker').click();
  var name = await waitFor('.ca-team-settings .ca-team-start input');
  enter(name, 'Alex');
  button('Start team', '.ca-team-settings').click();
  await waitFor(function () {return button('Atlas team settings');});
  check('start from All projects creates only the selected team', window.inboxWrites.some(function (w) {
    return w.project === 'Atlas' && w.room === null && w.change.kind === 'createReplicated' && w.change.sessions === true;
  }) && !!button('Invite person', '.ca-team-settings'));
  button('Close', '.ca-team-settings').click();
  await results(9);
  check('an unchecked-out project still has a team', !!button('Orchard team settings') && row('Ready before checkout').querySelector('.ca-team-project').title === 'Orchard');
  check('its unread messages count in the Team badge', badge() === previousBadge + 1);
  q('.ca-side-config').click();
  (await waitFor(function () {return button('Projects');})).click();
  var card = await waitFor(function () {return all('.ca-ucard').find(function (c) {return c.querySelector('.ca-ucard-name')?.textContent === 'Northwind';});});
  Array.from(card.querySelectorAll('button')).find(function (b) {return b.textContent === 'Team settings';}).click();
  await waitFor('.ca-team-settings');
  check('Settings shortcut names the correct team', q('.ca-team-settings .ca-dialog-head').textContent.includes('Northwind'));
  // One sidebar row is lit at a time, and folding the group that holds the open chat lights Team's.
  function lit() { return all('.ca-side .ca-nav.is-active').map(function (b) {return (b.querySelector('.ca-nav-label') || b).textContent.trim();}).join(); }
  button('Inbox', '.ca-team-tabs').click();
  await waitFor(function () {return lit() === 'Team';});
  check('one sidebar row lit while Team shows its tabs: Team’s, nothing under it', lit() === 'Team');
  var chat = q('.ca-side .ca-team-chat');
  var name = chat.querySelector('.ca-nav-label').textContent.trim();
  chat.click();
  await waitFor(function () {return lit() === name;});
  var head = chat.previousElementSibling;
  while (head && !head.classList.contains('ca-team-fold')) head = head.previousElementSibling;
  head.querySelector('button[aria-expanded]').click();
  await waitFor(function () {return lit() === 'Team';});
  check('folding the group of the open chat lights Team', lit() === 'Team');
  head.querySelector('button[aria-expanded]').click();
  await waitFor(function () {return lit() === name;});
  check('opening it again lights the chat', lit() === name);
  // Under All projects, Team's chats stay in the sidebar and its people on the folded rail,
  // whichever view shows: every joined team is read for them, not only while Team shows.
  function inSide(label) {return all('.ca-side .ca-nav').find(function (b) {return (b.querySelector('.ca-nav-label') || b).textContent.trim() === label;});}
  var teams = all('.ca-side .ca-team-fold').length;
  inSide('Sessions').click();
  await waitFor(function () {return !q('.ca-team-main') && !q('.ca-team-inbox');});
  if (!q('.ca-rail')) { q('.ca-sidetoggle').click(); await waitFor('.ca-rail'); }
  await waitFor(function () {return all('.ca-rail-btn .ca-team-face').length > 0;});
  check('in Sessions, the folded rail has Team’s people', all('.ca-rail-btn .ca-team-face').length > 0);
  q('.ca-sidetoggle').click();
  await waitFor('.ca-side');
  await wait(500);
  check('and the open sidebar every team it had in Team, with their chats, Sessions lit', teams > 1 && all('.ca-side .ca-team-fold').length === teams &&
    all('.ca-side .ca-team-chat').length > 0 && lit() === 'Sessions', all('.ca-side .ca-team-fold').length + ' of ' + teams + ' teams, ' + lit() + ' lit');
  // New channel is there too, and opens its dialog in Team.
  var add = q('.ca-side [aria-label^="New channel in"]');
  if (add) {
    add.click();
    await waitFor('.ca-team-picker');
    check('New channel from Sessions opens its dialog, in Team', !!q('.ca-team-picker') && !inSide('Sessions').classList.contains('is-active'));
  } else {
    note('no team this Mac hosts here: New channel from Sessions not tried');
  }
  done();
})().catch(stopped);
