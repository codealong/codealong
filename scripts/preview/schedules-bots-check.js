// Checks the Schedules view with bots (fake-tauri.js `withBots`: Security obligations, which starts
// its sessions in a Northwind worktree, woken by Weekday sweep and Vulnerability scan; Release
// captain, in Kestrel's, woken by Monday release prep; none of those schedules with a folder of its
// own): one that wakes a bot is listed in its bot's project (schedules.ts `scheduleProject`), Group
// by Bot puts each under its bot's heading with its face, the rest under No bot, and its panel
// names the bot's session among its sessions, a click on it showing that session's panel in the
// schedule's place, with the way back (SchedulePanel.tsx).
// @fixture-run: scripts/preview.sh schedules '' scripts/preview/schedules-bots-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'Northwind');
  localStorage.setItem('codealong.scheduleGroup', 'bot');
  localStorage.removeItem('codealong.scheduleSessionsOpen');
  var rows = function () { return all('.ca-schedrow'); };
  var nameOf = function (r) { return r.querySelector('.ca-schedrow-name').textContent; };
  var named = function (name) { return rows().filter(function (r) { return nameOf(r) === name; })[0]; };
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  };
  // Each group's heading and the schedules under it, by name.
  var groups = function () {
    return all('.ca-schedlist .ca-group').map(function (g) {
      var head = g.querySelector('.ca-grouphead');
      return { head: head, name: (head.querySelector('.ca-grouphead-name, .ca-grouphead-none') || {}).textContent, rows: all('.ca-schedrow', g).map(nameOf) };
    });
  };

  say('schedules bots check: waiting for the bots’ schedules');
  until(function () { return !!named('Weekday sweep'); }, 20000, 'Security obligations’ schedules')
    .then(function () {
      check('one that wakes a bot is listed in its bot’s project', !!named('Vulnerability scan') && !named('Monday release prep'), rows().map(nameOf).join(' | '));
      var gs = groups();
      var sec = gs.filter(function (g) { return g.name === 'Security obligations'; })[0];
      check('grouped by bot, the bot heads the schedules that wake it', !!sec && sec.rows.slice().sort().join(' | ') === 'Vulnerability scan | Weekday sweep', gs.map(function (g) { return g.name + ': ' + g.rows.join(', '); }).join(' / '));
      check('its heading names it as every heading does, with no face', !!sec && sec.head.classList.contains('is-bot-head') && !sec.head.querySelector('.ca-emblem'), sec ? sec.head.outerHTML.slice(0, 300) : 'no heading');
      var rest = gs.filter(function (g) { return g.name !== 'Security obligations'; });
      check('the ones that wake no bot are under No bot, last', rest.every(function (g, i) { return g.name === 'No bot' && i === rest.length - 1; }), rest.map(function (g) { return g.name; }).join(', '));
      check('and no session is set in under a schedule’s row', !q('.ca-schedlist .ca-lane.is-nested'), '');
      press(named('Weekday sweep'));
      return until(function () { return q('.ca-schedinsp-name') && q('.ca-schedinsp-name').textContent === 'Weekday sweep'; }, 3000, 'its panel');
    })
    .then(function () {
      var chips = all('.ca-schedinsp .ca-schedinsp-sessions .ca-places-group > .ca-chip:not(.ca-wtchip)');
      var bot = chips.filter(function (c) { return c.textContent.indexOf('Security obligations') >= 0; })[0];
      check('its panel names the bot’s session among its sessions', !!bot, chips.map(function (c) { return c.textContent; }).join(' | '));
      bot.click();
      return until(function () { return q('.ca-panelback'); }, 3000, 'the session’s panel in the schedule’s place');
    })
    .then(function (back) {
      check('a click shows that session’s panel in the schedule’s place, the way back naming the schedule', !q('.ca-schedinsp') && back.textContent.indexOf('Weekday sweep') >= 0, back.textContent);
      back.click();
      return until(function () { return q('.ca-schedinsp'); }, 3000, 'the schedule’s panel again');
    })
    .then(done)
    .catch(stopped);
})();
