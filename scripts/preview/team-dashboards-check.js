// Checks a dashboard shared with its project's team (ui/dashboards/ShareDialog.tsx,
// DashboardsHost.tsx): its menu asks who would have it and what of it before anything is shared, the
// sections that stay here among them; once it is, its bar says so, where a click stops it; and a
// teammate's is listed among the project's by their name, read only, with nothing to change on it.
// @fixture-run: PREVIEW_INIT=scripts/preview/team-dashboards-init.js PREVIEW_WAIT=60000 PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json PREVIEW_BOARDS=scripts/preview/dashboards-boards.json scripts/preview.sh dashboards '' scripts/preview/team-dashboards-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/team-dashboards-init.js PREVIEW_WAIT=60000 PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json PREVIEW_BOARDS=scripts/preview/dashboards-boards.json scripts/preview.sh dashboards '' scripts/preview/team-dashboards-check.js
(function () {
  var words = function (el) { return (el || {}).textContent || ''; };
  var nav = function (label) { return all('.ca-side-scroll .ca-nav').find(function (n) { return words(q('.ca-nav-label', n)) === label; }); };
  var button = function (root, text) { return all('button', root).find(function (b) { return words(b).trim() === text; }); };
  var bar = function () { return q('.ca-dash-head'); };
  var openMenu = async function () {
    var before = menus();
    rightClick(q('button.ca-dash-title'));
    await until(function () { return menus() > before; }, 3000, 'the dashboard’s menu');
  };
  say('team dashboards check: waiting for the dashboard');
  (async function () {
    try {
      await until(function () { return q('.ca-dash-sec[data-section="vulnerabilities"]'); }, 45000, 'the Security dashboard');
      check('one that isn’t shared says nothing of a team', !/Shared/.test(words(bar())), words(bar()));
      await openMenu();
      check('its menu offers to share it with its project’s team', menuLabels().indexOf('Share with Northwind’s team…') >= 0, menuLabels().join(' | '));
      menuItem('Share with Northwind’s team…')();
      var dialog = await until(function () { return q('.ca-dash-share-split') && q('.ca-dash-share'); }, 5000, 'the dialog');
      check('who would have it is said first', /Sam and Kim, and anyone who joins Northwind’s team later/.test(words(dialog)), words(dialog).slice(0, 300));
      var sides = all('.ca-dash-share-split section', dialog).map(words);
      check('with what they’d get', /^The team getsHeadlineVulnerabilities/.test(sides[0]) && !/Recent work|New findings/.test(sides[0]), sides[0]);
      check('and what stays: live sections and custom pages, and who wrote it', /Recent work · live sessions/.test(sides[1]) && /New findings by repo · custom page/.test(sides[1]) && /Who wrote it/.test(sides[1]), sides[1]);
      var box = dialog.getBoundingClientRect();
      check('all of it inside the dialog', all('.ca-dash-share-split li', dialog).every(function (li) { return li.getBoundingClientRect().right <= box.right; }) && box.bottom <= innerHeight, Math.round(box.width) + ' by ' + Math.round(box.height));
      check('and nothing is shared by looking', window.teamAsked.length === 0, JSON.stringify(window.teamAsked));

      button(dialog, 'Share with the team').click();
      var chip = await until(function () { return button(bar(), 'Shared'); }, 5000, 'the bar’s chip');
      var asked = window.teamAsked[0];
      check('sharing it asks that of the team that was shown', window.teamAsked.length === 1 && asked.project === 'Northwind' && asked.room === 'room' && asked.change.id === 'd-security' && asked.change.shared === true, JSON.stringify(window.teamAsked));
      check('and the dialog goes', !q('.ca-dash-share'));
      chip.click();
      dialog = await until(function () { return q('.ca-dash-share-split') && q('.ca-dash-share'); }, 5000, 'the dialog again');
      check('a click on it says who has it', /Sam and Kim have copies to read/.test(words(dialog)), words(dialog).slice(0, 300));
      button(dialog, 'Stop sharing').click();
      await until(function () { return !button(bar(), 'Shared'); }, 5000, 'the chip to go');
      check('and stops it', window.teamAsked.length === 2 && window.teamAsked[1].change.shared === false, JSON.stringify(window.teamAsked));

      nav('Release train · Sam').click();
      await until(function () { return q('.ca-dash-sec[data-section="open"]'); }, 5000, 'Sam’s dashboard');
      check('a teammate’s is read only, and says whose it is', /Read only/.test(words(bar())) && !!q('[title^="Sam shares this with the team"]', bar()), bar().innerHTML.slice(0, 400));
      check('with nothing to refresh, nor a menu on its sections', !button(bar(), 'Refresh') && !q('.ca-dash-sec-menu'));
      await openMenu();
      check('nor anything in its menu but the dashboards to show', menuLabels().join(' | ') === 'Security | Release health | Release train · Sam ✓ | New dashboard…', menuLabels().join(' | '));
      q('.ca-dash-item-pick').click();
      var panel = await until(function () { return q('.ca-dash-panel'); }, 3000, 'an item’s panel');
      check('its words are said to be Sam’s', /Written by Sam/.test(words(panel)), words(panel).slice(0, 300));
      done();
    } catch (e) { stopped(e); }
  })();
})();
