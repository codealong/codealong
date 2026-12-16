// @fixture-run: PREVIEW_INIT=scripts/preview/team-inbox-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/team-inbox-check.js
(async function () {
  function button(text, within) {
    return all((within || '') + ' button').find(function (b) {
      return b.getAttribute('aria-label') === text || (b.querySelector('.ca-nav-label') || b).textContent.trim() === text;
    });
  }
  function results(n) { return waitFor(function () {return all('.ca-team-inbox .ca-team-result').length === n;}); }
  function row(text) { return all('.ca-team-inbox .ca-team-result').find(function (b) {return b.textContent.includes(text);}); }
  function enter(el, value) {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', {bubbles: true}));
  }
  await results(8);
  check('project teams grouped below Team', all('.ca-team-fold').length === 2 && !!q('.ca-win-bar-end .ca-barplace'));
  check('newest conversation per room', row('fresh account') === q('.ca-team-result') && !row('setup flow'));
  check('aggregating leaves unread alone and has no presence', !window.inboxWrites.length && !window.inboxReads.some(function (r) {return r.presence;}));
  button('Unread').click(); await results(4);
  button('Mentions').click(); await results(2);
  check('mentions across teams', !!row('onboarding') && !!row('receipt'));
  button('All').click(); await results(8);
  var project = q('.ca-team-head select');
  project.value = 'Kestrel';
  project.dispatchEvent(new Event('change', {bubbles:true}));
  await results(4);
  var mark = button('Mark all read');
  mark.focus();
  var bounds = mark.getBoundingClientRect();
  var clip = mark.closest('.ca-team-filters').getBoundingClientRect();
  check('keyboard focus on Mark all read fits in the toolbar', document.activeElement === mark &&
    bounds.top - clip.top >= 4 && clip.bottom - bounds.bottom >= 4 && clip.right - bounds.right >= 4);
  row('fresh account').click();
  await waitFor('.ca-team-detail textarea');
  check('reply opens the right thread', q('.ca-team-detail').textContent.includes('fresh account') && q('.ca-team-head .ca-team-project').textContent.includes('Kestrel'));
  await waitFor(function () {return window.inboxWrites.some(function (w) {return w.change.kind === 'seen';});});
  check('opening a thread only reads in its team', window.inboxWrites.every(function (w) {return w.room === 'bird' && w.change.ids.join() === 'answer';}));
  check('presence names the selected room', window.inboxReads.some(function (r) {return r.presence && r.room === 'bird';}) &&
    !window.inboxReads.some(function (r) {return r.presence && r.room !== 'bird';}));
  check('global project stays put', q('.ca-projswitch-btn').textContent.includes('All projects'));
  button('Team settings').click();
  await waitFor('.ca-team-settings .ca-tabs');
  check('settings leave both panes in place', !!q('.ca-team-detail textarea') && q('.ca-team-settings .ca-dialog-head').textContent.includes('Kestrel'));
  button('Sharing', '.ca-team-settings').click();
  await waitFor('#ca-team-options-sharing:not([hidden])');
  check('publishing still requires a preview', !!button('Preview sharing', '.ca-team-settings'));
  button('Close', '.ca-team-settings').click();
  button('Back to list').click();
  await results(4);
  check('return keeps the filter', q('.ca-team-head select').value === 'Kestrel');
  project = q('.ca-team-head select');
  project.value = '';
  project.dispatchEvent(new Event('change',{bubbles:true}));
  await results(8);
  button('Direct').click(); await results(2);
  button('Save in Inbox', '.ca-team-entry').click();
  button('Saved').click(); await results(1);
  check('saving a shared id is local to one room', !!row('Mac mini'));
  button('Direct').click(); await results(2);
  row('Mac mini').click();
  var box = await waitFor('.ca-team-main textarea');
  enter(box, 'Northwind draft');
  button('Back to list').click(); await results(2);
  row('mobile changes').click();
  box = await waitFor('.ca-team-main textarea');
  check('same person in different rooms has separate drafts', box.value === '' && box.placeholder.includes('Kestrel'));
  enter(box, 'For Kestrel @Sam @Maya');
  (await waitFor('.ca-team-compose [aria-label="Send"]:enabled')).click();
  var sent = await waitFor(function () { return window.inboxWrites.find(function (r) {return r.change.kind === 'direct';}); });
  check('only the DM recipient can be mentioned', sent.change.post.mention.join() === 'sam');
  check('DM stays with the source room', sent.project === 'Kestrel' && sent.room === 'bird' && sent.change.post.topic.to === 'sam');
  button('Back to list').click(); await results(2);
  row('Mac mini').click();
  box = await waitFor('.ca-team-main textarea');
  check('draft restored', box.value === 'Northwind draft');
  button('Shared work').click();
  await waitFor('.ca-team-work');
  check('both projects have their own work', !!button('Review account setup') && !!button('Verify invoice totals'));
  var shop = button('Verify invoice totals').closest('.ca-team-repository');
  check('one repository heading and owner for both branches', shop.querySelectorAll('h3').length === 1 &&
    shop.querySelectorAll('.ca-team-branch').length === 2 && shop.querySelectorAll('.ca-team-author').length === 1);
  check('detached work stays visible, without a divider per branch', q('.ca-team-inbox').textContent.includes('Detached') &&
    getComputedStyle(q('.ca-team-branch')).borderTopWidth === '0px');
  enter(q('[aria-label="Find work across teams"]'), 'invoice');
  await waitFor(function () {return !button('Review account setup');});
  check('one work search across teams', !!button('Verify invoice totals'));
  check('filter prunes empty groups', all('.ca-team-repository').length === 1 && all('.ca-team-branch').length === 1);
  button('Threads').click(); await results(1);
  check('thread rollup identifies the source', row('fresh account').textContent.includes('Kestrel'));
  button('Search messages').click();
  var query = await waitFor('.ca-team-picker input');
  enter(query, 'setup flow');
  await waitFor(function () {return all('.ca-team-picker .ca-team-result').length === 1;});
  check('search reaches older messages', q('.ca-team-picker .ca-team-result').textContent.includes('setup flow'));
  button('Close', '.ca-team-picker').click();
  button('Kestrel team settings').click();
  await waitFor('.ca-team-settings');
  button('Computers', '.ca-team-settings').click();
  await waitFor('#ca-team-options-computers:not([hidden])');
  check('project menu opens linked devices', !!q('.ca-team-settings .ca-team-desktops'));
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
  button('Inbox').click(); await results(2);
  check('leaving the dialog clears the error', !q('.ca-team [role="alert"]'));
  button('All').click(); await results(8);
  var previousBadge = Number(button('Team').querySelector('.ca-nav-badge').textContent);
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
  check('an unchecked-out project still has a team', !!button('Orchard team settings') && row('Ready before checkout').textContent.includes('Orchard'));
  check('its unread messages count in the Team badge', Number(button('Team').querySelector('.ca-nav-badge').textContent) === previousBadge + 1);
  q('.ca-side-config').click();
  (await waitFor(function () {return button('Projects');})).click();
  var card = await waitFor(function () {return all('.ca-ucard').find(function (c) {return c.querySelector('.ca-ucard-name')?.textContent === 'Northwind';});});
  Array.from(card.querySelectorAll('button')).find(function (b) {return b.textContent === 'Team settings';}).click();
  await waitFor('.ca-team-settings');
  check('Settings shortcut names the correct team', q('.ca-team-settings .ca-dialog-head').textContent.includes('Northwind'));
  done();
})().catch(stopped);
