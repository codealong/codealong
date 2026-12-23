// Checks a dashboard's keeper (ui/dashboards/DashboardsHost.tsx `DashBar`, the engine's
// dashboards/keepers.rs): the bar names the bot that keeps it with the unified BotChip wearing its
// face, whose tooltip says what Refresh does and that the bot is asked to write a section again
// once it's out of date; a click on it shows the bot's session in Sessions (or its stand-in panel
// when it has none yet); that session's header has a chip for the dashboard, which asks the main
// window to show it; clicking the bot's face over the session opens its settings, whose Its
// work lists the dashboards it keeps (BotFace.tsx `BotWork`); a click on one there puts the
// settings away and asks the main window to show it, which shows it in the Dashboards view
// (useMainReveal.ts); and a dashboard a schedule keeps names the schedule, a click showing it in
// Schedules.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json PREVIEW_BOARDS=scripts/preview/dashboards-boards.json scripts/preview.sh dashboards '' scripts/preview/dashboard-keeper-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.view', 'dashboards');
  var keeper = function (words) { return all('.ca-dash-head button.ca-chip').filter(function (c) { return c.textContent.indexOf(words) >= 0; })[0]; };
  // The sidebar's entries of that name: a board can have a dashboard's.
  var navs = function (label) { return all('.ca-side-scroll .ca-nav').filter(function (n) { var l = n.querySelector('.ca-nav-label'); return l && l.textContent === label; }); };
  var nav = function (label) { return navs(label)[0]; };
  var keeps = function () { return all('.ca-botdlg .ca-botface-head').filter(function (h) { return /^Keeps/.test(h.textContent); })[0]; };

  say('dashboard-keeper check: waiting for the dashboard');
  // The first page after a build is slow to start on a busy Mac: its own budget is a minute.
  until(function () { return keeper('bot:security'); }, 45000, 'the Security dashboard’s keeper chip')
    .then(function (chip) {
      check('the bar names the bot that keeps it with BotChip and its face or icon', chip.tagName === 'BUTTON' && chip.classList.contains('ca-botchip') && !!(chip.querySelector('.ca-emblem') || chip.querySelector('svg')), chip.outerHTML.slice(0, 240));
      check('whose tooltip says what Refresh does, that the bot is asked once a section is out of date, and that a click shows its session', /Refresh wakes it/.test(chip.title) && /asked to write a section again once it's out of date/.test(chip.title) && /Click to show its session/.test(chip.title), chip.title);
      chip.click();
      return until(function () { return all('.ca-panelhead .ca-botmark').filter(function (c) { return /bot:security/.test(c.title); })[0]; }, 5000, 'the bot’s live session in Sessions');
    })
    .then(function (face) {
      check('a click shows the bot’s session in Sessions', /Security obligations/.test((q('.ca-sessinsp-title') || {}).textContent || '') && !q('.ca-botdlg'), (q('.ca-sessinsp-title') || {}).textContent);
      var kept = all('.ca-sessinsp-head .ca-keptchip');
      check('its session header has a chip for the dashboard it keeps, first of its chips', kept.length === 1 && kept[0].textContent === 'Security dashboard' && !kept[0].previousElementSibling, kept.map(function (c) { return c.outerHTML; }).join(' | ').slice(0, 300));
      kept[0].click();
      var asked = (last('show_main') || {}).reveal;
      check('a click on it asks the main window to show that dashboard', !!asked && asked.kind === 'dashboard' && asked.id === 'd-security' && asked.project === 'Northwind', JSON.stringify(asked));
      face.click();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'the bot’s settings from its face');
    })
    .then(function (dlg) {
      var name = q('.ca-botdlg-name');
      check('clicking its face opens the bot’s settings', /Bot settings/.test(dlg.textContent) && !!name && name.value === 'Security obligations', name ? name.value : dlg.textContent.slice(0, 200));
      var work = all('.ca-botdlg [role="tab"]').filter(function (t) { return /Its work/.test(t.textContent); })[0];
      work.click();
      return until(keeps, 5000, 'Keeps, under Its work');
    })
    .then(function (head) {
      var rows = all('.ca-botface-trigger', head.parentNode);
      check('Its work lists the dashboard it keeps, with its project', rows.length === 1 && /Security/.test(rows[0].textContent) && /Northwind/.test(rows[0].textContent), rows.map(function (r) { return r.textContent; }).join(' | '));
      check('saying it’s asked to write it, and that a click shows it', /asked to write a section again/.test(rows[0].title) && /show it in Dashboards/.test(rows[0].title), rows[0].title);
      var before = sent('show_main').length;
      rows[0].click();
      return until(function () { return sent('show_main').length > before && !q('.ca-botdlg'); }, 5000, 'the dashboard asked for, the settings put away');
    })
    .then(function () {
      var reveal = last('show_main').reveal;
      check('a click on it asks the main window to show that dashboard', !!reveal && reveal.kind === 'dashboard' && reveal.id === 'd-security' && reveal.project === 'Northwind', JSON.stringify(reveal));
      // As the app hands it on (front.rs `show_main`): the main window hears it from Sessions and returns to Dashboards.
      window.__emit('reveal', reveal);
      return until(function () { return keeper('bot:security'); }, 5000, 'the Security dashboard shown again');
    })
    .then(function () {
      check('and the main window shows it in the Dashboards view', /Security/.test(q('.ca-dash-title').textContent) && navs('Security').some(function (n) { return n.classList.contains('is-active'); }), q('.ca-dash-title').textContent);
      // A bot with no live session keeps it now: clicking its chip reveals its stand-in panel in Sessions.
      return window.__TAURI_INTERNALS__.invoke('dashboard_op', { op: { op: 'keeper', id: 'd-security', keeper: { kind: 'bot', id: 'b-rel' } } });
    })
    .then(function () {
      window.__emit('dashboards-changed', { project: 'Northwind', id: 'd-security', from: null });
      return until(function () { return keeper('bot:release'); }, 5000, 'the no-session bot’s chip');
    })
    .then(function (chip) {
      check('a bot with no live session says a click shows it in Sessions', /Click to show it in Sessions/.test(chip.title), chip.title);
      chip.click();
      return until(function () { return q('.ca-botinsp'); }, 5000, 'the bot’s stand-in panel in Sessions');
    })
    .then(function (panel) {
      check('clicking a no-session bot chip reveals its stand-in panel', /Release captain/.test((q('.ca-sessinsp-title', panel) || {}).textContent || ''), panel.textContent.slice(0, 200));
      // Return to Dashboards and switch the keeper to a schedule.
      window.__emit('reveal', { kind: 'dashboard', id: 'd-security', project: 'Northwind' });
      return until(function () { return keeper('bot:release'); }, 5000, 'back on the Security dashboard');
    })
    .then(function () {
      return window.__TAURI_INTERNALS__.invoke('dashboard_op', { op: { op: 'keeper', id: 'd-security', keeper: { kind: 'schedule', id: 's-bot-sweep' } } });
    })
    .then(function () {
      window.__emit('dashboards-changed', { project: 'Northwind', id: 'd-security', from: null });
      return until(function () { return keeper('Weekday sweep'); }, 5000, 'the schedule’s chip');
    })
    .then(function (chip) {
      check('a dashboard a schedule keeps names it, saying Refresh runs it', /Kept by the schedule Weekday sweep: Refresh runs it/.test(chip.title) && /Click to show it in Schedules/.test(chip.title), chip.title);
      chip.click();
      return until(function () { return q('.ca-schedinsp'); }, 5000, 'the schedule in Schedules');
    })
    .then(function (panel) {
      check('a click shows the schedule in Schedules', /Weekday sweep/.test(panel.textContent), panel.textContent.slice(0, 200));
      done();
    })
    .catch(stopped);
})();
