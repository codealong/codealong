// @fixture-run: PREVIEW_INIT=scripts/preview/team-todos-init.js PREVIEW_WAIT=30000 scripts/preview.sh todo '' scripts/preview/team-todos-check.js
(async function () {
  function rows(n) {return waitFor(function () {return all('.ca-joint-item').length === n;});}
  function row(title) {return all('.ca-joint-item button').find(function (b) {return b.textContent.includes(title);});}
  function enter(el, value) {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', {bubbles:true}));
  }
  function choose(label, value) {
    var el = q('select[aria-label="'+label+'"]');
    el.value = value;
    el.dispatchEvent(new Event('change', {bubbles:true}));
  }
  function write(n) {return waitFor(function () {return window.todoWrites.length >= n && !q('.ca-joint-details input:disabled') && !q('[aria-label="Assign team todo"]:disabled');});}
  function atRight(bar) {
    var switcher = bar.querySelector('[aria-label="Whose todos"]').getBoundingClientRect();
    return Math.abs(bar.getBoundingClientRect().right - parseFloat(getComputedStyle(bar).paddingRight) - switcher.right) < 1;
  }
  function lit() { return all('.ca-side .ca-nav.is-active').map(function (b) {return (b.querySelector('.ca-nav-label') || b).textContent.trim();}).join(); }
  function rightOf(bar, left) {
    var switcher = bar.querySelector('[aria-label="Whose todos"]').getBoundingClientRect();
    var tools = bar.querySelector(left).getBoundingClientRect();
    var edge = bar.getBoundingClientRect().right - parseFloat(getComputedStyle(bar).paddingRight);
    return Math.abs(edge - switcher.right) < 1 && tools.right <= switcher.left &&
      Math.abs((tools.top + tools.bottom) - (switcher.top + switcher.bottom)) < 2;
  }
  await rows(8);
  var list = q('.ca-joint-list');
  var bar = list.querySelector('.ca-listbar');
  var bounds = function (selector) {return bar.querySelector(selector).getBoundingClientRect();};
  function filtersFit(wrapped) {
    var assignee = bounds('[aria-label="Filter by assignee"]');
    var project = bounds('[aria-label="Filter team todos by project"]');
    var toggle = bounds('[aria-label="Whose todos"]');
    return atRight(bar) && bar.scrollWidth <= bar.clientWidth &&
      assignee.top === project.top && assignee.right <= project.left &&
      (wrapped ? assignee.top >= toggle.bottom : project.top < toggle.bottom && project.right <= toggle.left);
  }
  check('the team’s todos are Todo’s: Todo lit, and no Todos or Planning under Team', lit() === 'Todo' &&
    !all('.ca-side .ca-team-sub').some(function (b) {return /Todos|Planning/.test(b.textContent);}));
  // One row, as the head of every list and panel is (ListBar.css, PanelHead.css).
  check('the team’s bar is as tall as every list’s', bar.getBoundingClientRect().height === 60, String(bar.getBoundingClientRect().height));
  check('wide Team toolbar keeps both filters beside the switch, on the right', filtersFit(false));
  for (var width of [500, 450]) {
    list.style.flex = '0 0 ' + width + 'px';
    check('both filters wrap together below the switch at ' + width + 'px', filtersFit(true));
  }
  list.style.flex = '';
  check('one section for the same person in two projects', row('onboarding').closest('section') === row('offline').closest('section'));
  check('shared personal summaries start folded', !q('.ca-joint-summaries').textContent.includes('Shared checklist'));
  q('.ca-joint-summaries .ca-bay-toggle').click();
  await waitFor(function () { return q('.ca-joint-summaries').textContent.includes('Shared checklist'); });
  check('shared personal summaries stay read only', !q('.ca-joint-summaries .ca-team-row button'));
  var me = all('.ca-joint-rows .ca-bay-toggle').find(function (b) { return b.textContent.indexOf('Me') === 0; });
  me.click();
  await waitFor(function () { return !row('invoice layout'); });
  check('a section folds as a list’s do', me.getAttribute('aria-expanded') === 'false');
  me.click();
  await waitFor(function () { return row('invoice layout'); });
  choose('Filter by assignee', 'free');
  await rows(2);
  check('unassigned excludes expired identities', !row('sign-in') && !!row('empty cart'));
  choose('Filter by assignee', 'b');
  await rows(2);
  var member = q('[aria-label="Filter by assignee"]');
  var widthWithRoom = member.getBoundingClientRect().width;
  member.style.flex = 'none';
  check('wide toolbar leaves room for the full assignee and projects', widthWithRoom >= member.getBoundingClientRect().width);
  member.style.flex = '';
  list.style.flex = '0 0 508px';
  check('the toolbar stays on one line until filters wrap together', filtersFit(false));
  list.style.flex = '';
  check('same teammate across projects', !!row('offline') && !!row('onboarding'));
  choose('Filter by assignee', '');
  await rows(8);
  check('switch from personal to Team shows all joined lists', !!row('offline') && !!row('onboarding') && !q('.ca-listbar-add'));
  check('same person on two computers appears once', q('[aria-label="Assign team todo"]').options.length === 3);
  check('expired identity asks for reassignment', !!row('sign-in').querySelector('[title="Needs reassignment"]'));
  q('[aria-label="Edit team todo title"]').click();
  enter(await waitFor('[aria-label="Todo title"]'), 'My unfinished title');
  window.todoRooms.Northwind.todos[0].title = 'Another title';
  window.todoRooms.Northwind.todos[0].versions.title = 'changed';
  window.todoRooms.Northwind.todos[1].at = Date.now();
  choose('Assign team todo', 'north-alex');
  await waitFor(function () {return q('[aria-label="Assign team todo"]').value === 'north-alex';});
  await write(1);
  await waitFor('.ca-joint-field [role="alert"]');
  check('an incoming edit stays on the correct task and keeps the local draft',
    q('[aria-label="Todo title"]').value === 'My unfinished title' && q('.ca-joint-field button[type="submit"]').disabled);
  all('.ca-joint-field button').find(function (b) {return b.textContent === 'Cancel';}).click();
  check('assignment uses membership in the selected room', window.todoWrites[0].room === 'north' && window.todoWrites[0].change.edit.assignee === 'north-alex');
  check('matching task in another room unchanged', window.todoRooms.Kestrel.todos[0].assignee === 'bird-sam');
  row('onboarding').click();
  await waitFor(function () {return q('.ca-joint-details .ca-panelhead h3')?.textContent.includes('onboarding');});
  (await waitFor('[aria-label="Team todo status"] button:last-child')).click();
  await waitFor(function () {return row('onboarding')?.closest('.ca-joint-item')?.querySelector('input:checked:enabled');});
  await write(2);
  check('done targets the right project', window.todoWrites[1].room === 'bird' && window.todoWrites[1].change.edit.status === 'done');
  row('onboarding').closest('.ca-joint-item').querySelector('input').click();
  await waitFor(function () {return row('onboarding')?.closest('.ca-joint-item')?.querySelector('input:enabled:not(:checked)');});
  await write(3);
  check('reopen includes prior version', window.todoWrites[2].change.edit.after === 'v2' && window.todoWrites[2].change.edit.status === 'todo');
  enter(q('[aria-label="New team todo"]'), 'Review the demo');
  check('no implicit cross-project destination', !q('[aria-label="Add to project"]').value && q('.ca-joint-add button').disabled);
  choose('Add to project','bird');
  await waitFor('[aria-label="Assign new todo"]');
  choose('Assign new todo', 'bird-sam');
  (await waitFor('.ca-joint-add button:enabled')).click();
  await rows(9);
  check('rapid entry retains the destination and focus', q('[aria-label="Add to project"]').value === 'bird' &&
    document.activeElement === q('[aria-label="New team todo"]'));
  check('assignment on create uses the chosen room', window.todoWrites[3].change.edit.assignee === 'bird-sam');
  check('new todo belongs to one team', window.todoWrites[3].project === 'Kestrel' && !window.todoWrites[3].change.id);
  await waitFor(function () {return q('.ca-joint-details .ca-panelhead h3')?.textContent.includes('Review the demo');});
  all('.ca-joint-details button').find(function (b) {return b.textContent === 'Assign to me';}).click();
  await waitFor(function () {return q('[aria-label="Assign team todo"]').value === 'bird-alex';});
  await write(5);
  check('linked computer claims for its person', window.todoWrites[4].change.edit.assignee === 'bird-alex');
  q('[aria-label="Edit team todo title"]').click();
  enter(await waitFor('[aria-label="Todo title"]'), 'Review the preview');
  (await waitFor('.ca-joint-field button[type="submit"]:enabled')).click();
  await waitFor(function () {return row('Review the preview') && !q('[aria-label="Todo title"]');});
  q('[aria-label="Edit team todo description"]').click();
  enter(await waitFor('[aria-label="Todo description"]'), 'Print and mobile @sam');
  (await waitFor('.ca-joint-field button[type="submit"]')).click();
  await write(7);
  check('description mentions the right person', window.todoWrites[6].change.mention.join() === 'b');
  check('title and description update independently', window.todoWrites[6].change.edit.after === 'new-4' &&
    window.todoRooms.Kestrel.todos[3].description === 'Print and mobile @sam');
  choose('Filter team todos by project', 'Northwind'); await rows(5);
  check('filter stays inside the view', q('.ca-projswitch-btn').textContent.includes('All projects') && !row('onboarding'));
  enter(q('[aria-label="New team todo"]'), 'Plan the next release');
  (await waitFor('.ca-joint-add button:enabled')).click();
  await rows(6);
  check('a todo added under a project filter opens there, editable', q('.ca-joint-details .ca-panelhead h3').textContent.includes('Plan the next release') &&
    q('[aria-label="Filter team todos by project"]').value === 'Northwind');
  choose('Filter by assignee', 'b');
  await waitFor(function () {return q('[aria-label="Assign new todo"]')?.value === 'north-sam';});
  check('the next title follows the new filter after saving', !q('[aria-label="New team todo"]').value);
  q('[aria-label="Whose todos"] button:first-child').click();
  await waitFor('.ca-listbar-add');
  check('personal todos untouched', !q('.ca-joint') && !document.body.textContent.includes('Review the preview'));
  var personal = q('.ca-listbar');
  check('Mine has View on the left and the switch on the right', rightOf(personal, '.ca-viewmenu-btn'));
  check('its bar is as tall as every list’s', personal.getBoundingClientRect().height === 60, String(personal.getBoundingClientRect().height));
  var gap = personal.querySelector('[aria-label="Whose todos"]').getBoundingClientRect().left - personal.querySelector('.ca-listbar-add').getBoundingClientRect().right;
  check('New todo is right before the switch', gap >= 0 && gap <= 16, gap + 'px between');
  check('Mine is the one picked', q('[aria-label="Whose todos"] [aria-pressed="true"]').textContent === 'Mine');
  // Nothing narrowing the list, at the narrowest the board gets: Find opens in the title's place.
  var board = q('.ca-board');
  board.style.flex = '0 0 452px';
  board.style.width = '452px';
  press(document.body, '/', {code: 'Slash'});
  var find = await waitFor('.ca-listfind input');
  check('beside Find, the switch keeps the right end', atRight(personal) && personal.scrollWidth <= personal.clientWidth);
  press(find, 'Escape', {code: 'Escape'});
  await waitFor(function () {return !q('.ca-listfind');});
  // Three of the View menu's filters on (prelude.js `viewFilters`), then the menu put away.
  var chips = all('.ca-side-chip', await waitFor(viewFilters));
  for (var chip of chips.slice(0, 3)) chip.click();
  await waitFor('.ca-listfilters');
  var pop = q('.ca-viewmenu-pop').getBoundingClientRect();
  var room = board.getBoundingClientRect();
  check('View’s menu is whole inside the board, New todo and the switch after it', pop.left >= room.left && pop.right <= room.right && q('.ca-viewmenu-pop').scrollWidth <= q('.ca-viewmenu-pop').clientWidth + 1, JSON.stringify({pop: [pop.left, pop.right], room: [room.left, room.right], scroll: [q('.ca-viewmenu-pop').scrollWidth, q('.ca-viewmenu-pop').clientWidth]}));
  q('.ca-viewmenu-btn').click();
  await waitFor(function () {return !q('.ca-viewmenu-pop');});
  press(document.body, '/', {code: 'Slash'});
  await waitFor('.ca-listfind input');
  check('Find and the filters take lines of their own without moving the switch', rightOf(personal, '.ca-viewmenu-btn') &&
    personal.querySelector('.ca-listfilters').getBoundingClientRect().top >= personal.querySelector('[aria-label="Whose todos"]').getBoundingClientRect().bottom &&
    personal.scrollWidth <= personal.clientWidth);
  // Team's own row is the way back to its own pages: from the team's todos, and after Mine.
  function teamRow() {return all('.ca-side .ca-nav').find(function (b) {return (b.querySelector('.ca-nav-label') || b).textContent.trim() === 'Team';});}
  q('[aria-label="Whose todos"] button:last-child').click();
  await waitFor('.ca-joint');
  teamRow().click();
  await waitFor(function () {return !q('.ca-joint') && lit() === 'Team';});
  check('Team from the team’s todos opens its Inbox tab, Team lit', !!q('.ca-team-inbox') && lit() === 'Team' &&
    q('.ca-team-tabs [aria-selected="true"]').textContent === 'Inbox');
  all('.ca-side .ca-nav').find(function (b) {return (b.querySelector('.ca-nav-label') || b).textContent.trim() === 'Todo';}).click();
  (await waitFor('[aria-label="Whose todos"] button:last-child')).click();
  await waitFor('.ca-joint');
  q('[aria-label="Whose todos"] button:first-child').click();
  await waitFor('.ca-listbar-add');
  teamRow().click();
  await waitFor(function () {return !!q('.ca-team-inbox');});
  check('Team after going back to Mine opens its Inbox, not the team’s todos', !q('.ca-joint') && lit() === 'Team');
  done();
})().catch(stopped);
