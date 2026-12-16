// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions Kestrel scripts/preview/project-invite-check.js
// Hosting, inviting and publishing are three different decisions. The confirmation
// must name the same room and repository scope as the preview.
(async function () {
  var v = null;
  var changes = [];
  var options = {activity: false, titles: false, conversations: false, todos: false};
  mockInvoke({
    team_view: function () { return JSON.parse(JSON.stringify(v)); },
    team_change: function (args) {
      changes.push(args);
      var c = args.change;
      if (c.kind === 'create') {
        v = {
          me: 'me', host: 'me', room: 'room', waiting: false, online: true, pending: [],
          members: [{id: 'me', name: c.name, comment: true}], channels: ['general'],
          active: [], messages: [], queued: [], unread: [], options: options, localKeys: {}, error: null,
        };
      }
      if (c.kind === 'invite') return 'made-up-code';
      if (c.kind === 'publish') v.options = c.options;
      return null;
    },
    team_preview: {scope: 'pinned', feed: {worktrees: [{id: 'w', repo: 'test/shop', sessions: [], branch: 'main', pr: null}], todos: []}},
  });
  function button(word) {
    return all('.ca-team button').find(function (b) { return b.textContent.trim() === word; });
  }
  var toggle = await waitFor(function () { return q('.ca-rail-btn[aria-label="Team"]') || all('.ca-nav-label').find(function (x) { return x.textContent === 'Team'; }); });
  toggle.click();
  var box = await waitFor('.ca-team-start input');
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(box, 'Sam');
  box.dispatchEvent(new Event('input', {bubbles: true}));
  var start = await waitFor(function () { return q('.ca-team-start button[type=submit]:enabled'); });
  function option(text) {
    return all('.ca-team-start label').find(function (label) { return label.textContent.includes(text); }).querySelector('input');
  }
  var sessions = option('Share project sessions');
  check('setup explains agent access before sharing by default', sessions.checked && q('.ca-team-start').textContent.includes('their agents'));
  sessions.click();
  check('linked computers on for new teams', option('Include my linked computers').checked);
  var offline = option('Keep shared work available offline');
  check('new teams default to keeping shared work', offline.checked);
  offline.click();
  start.click();
  var person = await waitFor(function () { return button('Invite person'); });
  check('start passes linking choice without publishing', changes[0].change.computers && changes[0].change.sessions === false && !v.options.activity);
  button('Computers').click();
  await waitFor('#ca-team-options-computers:not([hidden])');
  check('existing host can manage computer inclusion before the first invitation', all('.ca-team label').some(function (l) { return l.textContent.includes('Include my linked computers'); }));
  button('Members').click();
  await waitFor('#ca-team-options-members:not([hidden])');
  person.click();
  var invite = await waitFor(function () { return button('Create invitation'); });
  invite.click();
  await waitFor('.ca-team input[readonly]');
  check('host and invitation publish nothing', changes.length === 2 && !v.options.activity);
  check('read only by default', changes[1].change.comment === false);
  button('Sharing').click();
  await waitFor('#ca-team-options-sharing:not([hidden])');
  check('existing teams see agent access before publishing', q('#ca-team-options-sharing').textContent.includes('Their agents'));
  var activity = all('.ca-team label').find(function (el) { return el.textContent.includes('Repositories'); });
  activity.querySelector('input').click();
  var preview = await waitFor(function () { return button('Preview sharing'); });
  preview.click();
  var publish = await waitFor(function () { return button('Share with this team'); });
  check('preview names a repo before consent', q('.ca-team-preview').textContent.includes('test/shop') && changes.length === 2);
  publish.click();
  var stop = await waitFor(function () { return button('Stop sharing my work'); });
  check('bound to room and repo selection', changes[2].room === 'room' && changes[2].change.scope === 'pinned');
  check('metadata only', v.options.activity && !v.options.conversations && !v.options.titles && !v.options.todos);
  stop.click();
  await waitFor(function () { return !v.options.activity; });
  check('can withdraw', !v.options.activity);
  v.members.push({id: 'desk', name: 'Studio', comment: true});
  v.identity = {owners: {desk: 'me'}, requesting: null, requests: []};
  v.automatic = {desk: 'me'};
  v.includeComputers = true;
  v.active.push({member: 'desk', feed: {todos: [], worktrees: []}, presence: {typing: false, looking: null}});
  button('Computers').click();
  await waitFor('#ca-team-options-computers:not([hidden])');
  var desktops = await waitFor('.ca-team-desktops');
  check('both computers under one person retain their own sharing state', all('.ca-team-desktops .ca-team-row').length === 2 &&
    desktops.textContent.includes('Studio') && desktops.textContent.includes('Nothing shared') && !q('.ca-team-chat .ca-team-face'));
  check('automatic links follow their owner', !button('Unlink') && !!q('.ca-team-members details input[disabled]'));
  done();
})().catch(stopped);
