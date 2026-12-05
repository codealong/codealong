// Checks a dashboard's keeper (ui/dashboards/DashboardsHost.tsx `DashBar`, the engine's
// dashboards/keepers.rs): the bar names the bot that keeps it as a chip whose tooltip says what
// Refresh does and that the bot is asked to write a section again once it's out of date, and a
// click on it opens the bot's settings, whose Its work lists the dashboards it keeps (BotFace.tsx
// `BotWork`); a click on one there puts the settings away and asks the main window to show it,
// which shows it in the Dashboards view (useMainReveal.ts); and a dashboard a schedule keeps names
// the schedule, a click showing it in Schedules.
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
      check('the bar names the bot that keeps it, as a chip a click acts on', chip.tagName === 'BUTTON' && !!chip.querySelector('svg'), chip.outerHTML.slice(0, 200));
      check('whose tooltip says what Refresh does, that the bot is asked once a section is out of date, and what a click does', /Refresh wakes it/.test(chip.title) && /asked to write a section again once it's out of date/.test(chip.title) && /Click to open its settings/.test(chip.title), chip.title);
      chip.click();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'the bot’s settings');
    })
    .then(function (dlg) {
      var name = q('.ca-botdlg-name');
      check('a click opens the bot’s settings', /Bot settings/.test(dlg.textContent) && !!name && name.value === 'Security obligations', name ? name.value : dlg.textContent.slice(0, 200));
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
      // Another one first, so what the ask does is seen.
      nav('Release health').click();
      return until(function () { return q('.ca-dash-empty'); }, 5000, 'the other dashboard').then(function () { return reveal; });
    })
    .then(function (reveal) {
      // As the app hands it on (front.rs `show_main`): the main window hears it.
      window.__emit('reveal', reveal);
      return until(function () { return keeper('bot:security'); }, 5000, 'the Security dashboard shown again');
    })
    .then(function () {
      check('and the main window shows it in the Dashboards view', /Security/.test(q('.ca-dash-title').textContent) && navs('Security').some(function (n) { return n.classList.contains('is-active'); }), q('.ca-dash-title').textContent);
      // A schedule keeps it now, as `codealong dashboard keeper` would have it.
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
