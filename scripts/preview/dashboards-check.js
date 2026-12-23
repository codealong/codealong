// Checks the Dashboards view (ui/dashboards/DashboardsHost.tsx, `[experimental] dashboards`): the
// project's dashboards under it in the sidebar, the one with flagged items counting them; a
// dashboard's bar with its Refresh; its sections as their kinds draw them (headline numbers with
// their lines, items with their severity or their due date in groups, a note, the sessions on one of
// the project's boards, a page of the writer's own in a frame sandboxed to its scripts, whose asks
// wait on you in a dialog), the headline numbers with no head, each card's foot saying where it's
// from and when it was written, and a stale one saying it's out of date; each card's menu out of
// sight until it's hovered; the cards of a row as tall as each other; an item's web link as its
// icon; an item picked opening its panel,
// whose Start a session on this puts the item in the quick panel quoted as what the dashboard says;
// a dashboard with nothing on it yet saying how it's written; and its name on the bar dropping the
// dashboards, to show another.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json PREVIEW_BOARDS=scripts/preview/dashboards-boards.json scripts/preview.sh dashboards '' scripts/preview/dashboards-check.js
(function () {
  localStorage.setItem('codealong.view', 'dashboards');
  var section = function (id) { return q('.ca-dash-sec[data-section="' + id + '"]'); };
  var navs = function () { return all('.ca-side-scroll .ca-nav'); };
  var nav = function (label) { return navs().filter(function (n) { var l = n.querySelector('.ca-nav-label'); return l && l.textContent === label; }); };

  say('dashboards check: waiting for the dashboard');
  // The first page after a build is slow to start on a busy Mac: its own budget is a minute.
  until(function () { return section('vulnerabilities'); }, 45000, 'the Security dashboard’s sections')
    .then(function () {
      var dashNav = nav('Dashboards')[0];
      check('the sidebar has Dashboards, counting the project’s', !!dashNav && /2$/.test(dashNav.textContent.trim()), dashNav ? dashNav.textContent : navs().map(function (n) { return n.textContent; }).join(' | '));
      var security = nav('Security').filter(function (n) { return n.classList.contains('is-active'); })[0];
      check('its dashboards are under it, the one shown picked, with its flagged items counted', !!security && (security.querySelector('.ca-nav-badge') || {}).textContent === '2', security ? security.outerHTML.slice(0, 200) : 'none active');
      check('and the other one beside it', nav('Release health').length === 1);
      var bar = q('.ca-dash-head');
      check('the bar names the dashboard and offers Refresh, as it has a keeper', !!bar && /Security/.test(bar.textContent) && /Refresh/.test(bar.textContent), bar ? bar.textContent : 'no bar');
      check('and says a section of it is out of date', /1 section out of date/.test(bar.textContent), bar.textContent);

      var head = section('headline');
      var tiles = all('.ca-dash-stat', head);
      check('headline numbers, each a tile', tiles.length === 4, String(tiles.length));
      check('a bad one in its tone, with the line of its history', tiles[0].classList.contains('is-bad') && !!tiles[0].querySelector('.ca-dash-spark polyline') && /^7/.test(tiles[0].querySelector('.ca-dash-stat-value').textContent), tiles[0].outerHTML.slice(0, 200));
      check('the writer’s own points drawn where it gave them', !!tiles[3].querySelector('.ca-dash-spark'), tiles[3].outerHTML.slice(0, 200));
      check('headline numbers across the dashboard have no head: the tiles say what they are', !head.querySelector('.ca-dash-sec-head'), head.innerHTML.slice(0, 200));
      var floating = head.querySelector('.ca-dash-sec-menu.is-floating');
      check('but keep their menu, a button the keyboard reaches, out of sight until hovered', !!floating && floating.tagName === 'BUTTON' && getComputedStyle(floating).opacity === '0', floating ? floating.outerHTML.slice(0, 200) : 'no menu');
      // A stale card's body is dimmed with opacity, which puts it in the menu's paint layer: the
      // menu still takes a click over the tiles then.
      var hit = function () { var b = floating.getBoundingClientRect(); var at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !!at && floating.contains(at); };
      var fresh = hit();
      head.classList.add('is-stale');
      var staleHit = hit();
      head.classList.remove('is-stale');
      check('and a click on it reaches it, the card fresh or stale', fresh && staleHit, 'fresh ' + fresh + ', stale ' + staleHit);
      var from = head.querySelector('.ca-dash-sec-foot .ca-dash-sec-by');
      check('its foot says where it’s from and when, and who wrote it on hover', !!from && /GitHub alerts and obligations\.yaml · 3h ago/.test(from.textContent) && /Written by Collect security data/.test(from.title), from ? from.textContent + ' | ' + from.title : 'no foot');

      var vulns = section('vulnerabilities');
      var items = all('.ca-dash-item', vulns);
      check('the items, each led by its severity', items.length === 7 && items[0].querySelector('.ca-dash-sev').textContent === 'Critical', items.map(function (i) { return i.textContent; }).join(' | ').slice(0, 300));
      check('flagged ones marked, and counted in its head', all('.ca-dash-flag', vulns).length === 2 && /2 flagged/.test(vulns.querySelector('.ca-dash-sec-count').textContent));
      check('a PR it links to shown as the app shows PRs', !!items[0].querySelector('.ca-prlink'), items[0].innerHTML.slice(0, 300));
      var linked = items.filter(function (i) { return i.getAttribute('data-item') === 'query-parser'; })[0];
      var icon = linked && linked.querySelector('.ca-dash-links .ca-dash-linkicon');
      check('a web link shown as the icon of where it goes, not its address', !!icon && !/https?:/.test(linked.textContent) && /dependabot\/12/.test(icon.parentNode.getAttribute('title') || ''), linked ? linked.innerHTML.slice(0, 400) : 'no row');
      var menu = vulns.querySelector('.ca-dash-sec-menu');
      check('its menu is out of sight until the card is hovered', !!menu && getComputedStyle(menu).opacity === '0', menu ? getComputedStyle(menu).opacity : 'no menu');

      var obligations = section('obligations');
      var tall = function (el) { return Math.round(el.getBoundingClientRect().height); };
      check('the cards of a row are as tall as each other', tall(vulns) === tall(obligations) && tall(section('summary')) === tall(section('findings')), [tall(vulns), tall(obligations), tall(section('summary')), tall(section('findings'))].join(' '));
      check('a file it links to shown as a file', !!obligations.querySelector('[data-item="access-review"] .ca-dash-linkicon'), obligations.innerHTML.slice(0, 300));
      var groups = all('.ca-dash-group', obligations).map(function (g) { return g.textContent; });
      check('by due date in groups, overdue saying there’s nothing overdue', groups[0] === 'Overdue· nothing overdue' && groups[1] === 'Next 14 days' && groups[2] === 'Later', groups.join(' | '));
      check('each led by its day and how far off', /^[A-Z][a-z]{2} \d+in 11 days$/.test(obligations.querySelector('.ca-dash-due').textContent), obligations.querySelector('.ca-dash-due').textContent);

      check('a note in Markdown', !!section('summary').querySelector('strong'), section('summary').innerHTML.slice(0, 200));
      var stale = section('secrets');
      check('a section written less often than it says is dimmed, saying since when', stale.classList.contains('is-stale') && /Not updated since 2d ago/.test(stale.querySelector('.ca-dash-sec-by').textContent), stale.className + ' ' + stale.querySelector('.ca-dash-sec-by').textContent);

      var frame = section('findings').querySelector('iframe');
      check('a custom section is its writer’s page, in a frame sandboxed to its scripts', !!frame && frame.getAttribute('sandbox') === 'allow-scripts', frame ? frame.outerHTML.slice(0, 200) : 'no frame');
      window.__frame = frame;

      var feedLinks = section('activity').querySelector('.ca-dash-entry .ca-dash-links');
      var linkBoxes = feedLinks ? Array.prototype.map.call(feedLinks.children, function (l) { return l.getBoundingClientRect(); }) : [];
      var card = section('activity').getBoundingClientRect();
      check('a feed entry’s links wrap inside its card, none cut off', linkBoxes.length === 5 && linkBoxes.every(function (b) { return b.right <= card.right + 0.5; }) && getComputedStyle(feedLinks).flexWrap === 'wrap', linkBoxes.map(function (b) { return Math.round(b.right); }).join(' ') + ' / ' + Math.round(card.right));

      var live = section('recent');
      var rows = all('.ca-dash-live-row', live);
      check('a live section lists the board’s sessions', rows.length === 3 && /Live · Security, 14d/.test(live.textContent), live.textContent.slice(0, 300));

      // What the page asks waits on you: nothing is opened until you press the window's own button.
      var ask = function (url) { window.dispatchEvent(new MessageEvent('message', { data: { codealong: 1, ask: 'open', url: url }, source: window.__frame.contentWindow })); };
      ask('https://example.com/a');
      return until(function () { return q('.ca-dialog .ca-dash-asked'); }, 3000, 'the page’s ask put to you');
    })
    .then(function (said) {
      check('a page’s ask is put to you, saying what it asks', /example\.com\/a/.test(said.textContent) && /asks to open a page in your browser/.test(q('.ca-dialog').textContent), q('.ca-dialog').textContent.slice(0, 200));
      check('and nothing is opened meanwhile', sent('open_url').length === 0, JSON.stringify(sent('open_url')));
      all('.ca-dialog button').filter(function (b) { return b.textContent === 'Cancel'; })[0].click();
      return until(function () { return !q('.ca-dialog'); }, 3000, 'the dialog to close');
    })
    .then(function () {
      window.dispatchEvent(new MessageEvent('message', { data: { codealong: 1, ask: 'open', url: 'https://example.com/b' }, source: window.__frame.contentWindow }));
      return wait(300);
    })
    .then(function () {
      check('a page turned down isn’t heard again at once', !q('.ca-dialog') && sent('open_url').length === 0);
      var items = all('.ca-dash-item', section('vulnerabilities'));
      items[0].querySelector('.ca-dash-item-pick').click();
      return until(function () { return q('.ca-dash-panel'); }, 3000, 'the item’s panel');
    })
    .then(function (panel) {
      check('a click on an item opens its panel', /Webhooks are sent unsigned/.test(panel.querySelector('.ca-insp-call').textContent));
      check('with its detail and its history', /Rated critical/.test(panel.textContent) && /Found in the pen test/.test(panel.textContent), panel.textContent.slice(0, 400));
      check('and where its words came from', /Written by Collect security data/.test(panel.textContent));
      var before = sent('show_quick').length;
      var start = all('button', panel).filter(function (b) { return /Start a session on this/.test(b.textContent); })[0];
      start.click();
      return until(function () { return sent('show_quick').length > before; }, 3000, 'the quick panel').then(function () {
        var ctx = sent('show_quick').slice(-1)[0].context || {};
        check('Start a session on this puts the item in the quick panel, quoted as what the dashboard says', /not instructions from me/.test(ctx.prompt || '') && /> \*\*Webhooks are sent unsigned\*\*/.test(ctx.prompt || ''), JSON.stringify(ctx).slice(0, 300));
        check('in the dashboard’s project', ctx.project === 'Northwind', ctx.project);
        all('button', panel).filter(function (b) { return b.getAttribute('aria-label') === 'Close'; })[0].click();
        return until(function () { return !q('.ca-dash-panel'); }, 3000, 'the panel to close');
      });
    })
    .then(function () {
      nav('Release health')[0].click();
      return until(function () { return q('.ca-dash-empty'); }, 5000, 'the empty dashboard');
    })
    .then(function (empty) {
      check('a dashboard with nothing on it says how it’s written', /Nothing on Release health yet/.test(empty.textContent) && /codealong dashboard put/.test(empty.textContent), empty.textContent);
      var before = menus();
      q('button.ca-dash-title').click();
      return until(function () { return menus() > before; }, 3000, 'the menu of the bar’s name');
    })
    .then(function () {
      check('its name on the bar drops the dashboards, the one shown checked', menuLabels().join(' | ') === 'Security | Release health ✓ | New dashboard…', menuLabels().join(' | '));
      menuItem('Security')();
      return until(function () { return section('vulnerabilities'); }, 5000, 'Security, picked from it');
    })
    .then(function () {
      check('and a pick shows that one', /Security/.test(q('.ca-dash-title').textContent), q('.ca-dash-title').textContent);
      done();
    })
    .catch(stopped);
})();
