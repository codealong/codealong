// Checks keeping the quick panel's list to one type of thing (quickTypes.ts, QuickBar.tsx
// `TypesMenu`): the button beside the project's opens a menu under itself, within the card, of the
// types there are with how many of each, which typing goes through with no filter drawn; a type
// picked lists all there is of it, as many as its line said; the button and the way back stay in
// sight under a prompt that finds none of it, whose ⏎ is still Start's; and a search of everything
// finds a schedule and a dashboard, ⏎ showing the one in the main window.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEDULES=scripts/preview/schedules-sample.json PREVIEW_DASHBOARDS=scripts/preview/dashboards-sample.json PREVIEW_BOARDS=scripts/preview/boards-sample.json scripts/preview.sh quick '' scripts/preview/quick-types-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.quick.project', 'All projects');
  var input = function () { return q('.ca-quick-input textarea'); };
  var button = function () { return q('.ca-quick-scope .ca-quick-types'); };
  var says = function () { var b = button(); return b ? b.textContent : 'none'; };
  var menu = function () { return q('.ca-quick-typesmenu .ca-picker'); };
  var lines = function () { return all('.ca-quick-typesmenu .ca-picker-opt'); };
  var rows = function () { return all('.ca-quick-list .ca-quick-row'); };
  var open = function () {
    key(document.activeElement, { key: 's', code: 'KeyS', metaKey: true });
    return until(function () { return !!menu(); }, 3000, 'the types’ menu on ⌘S');
  };
  var many = {};

  say('quick types check: waiting for the panel');
  until(function () { return !!input() && !!button() && rows().length > 1; }, 20000, 'the panel’s list')
    .then(function () {
      check('it opens on everything, with no way back to it', says() === 'Everything' && !q('.ca-quick-scope-all'), says());
      button().click();
      return until(function () { return !!menu(); }, 3000, 'the types’ menu');
    })
    .then(function () { return until(function () { return lines().length === 8; }, 5000, 'every type there is (' + lines().length + ')'); })
    .then(function () {
      var at = menu().getBoundingClientRect();
      var from = button().getBoundingClientRect();
      var card = q('.ca-quick').getBoundingClientRect();
      check('the menu is under its button, within the card', at.top >= from.bottom && at.top - from.bottom < 16 && at.left <= from.left + 1 && at.right > from.left && at.right <= card.right && at.bottom <= card.bottom, JSON.stringify([at.top - from.bottom, at.left - from.left, card.right - at.right, card.bottom - at.bottom]));
      var shown = q('.ca-picker-find', menu()).getBoundingClientRect();
      check('and shows no filter, which has the keyboard', shown.height <= 1 && !!document.activeElement.closest('.ca-quick-typesmenu'), shown.height + ' ' + document.activeElement.className);
      lines().forEach(function (l) { var n = q('.ca-quick-howmany', l); if (n) many[q('.ca-picker-title', l).textContent] = Number(n.textContent); });
      type(document.activeElement, 'sche');
      return until(function () { return lines().length === 1; }, 3000, 'typing going to Schedules');
    })
    .then(function () {
      key(document.activeElement, { key: 'Enter', code: 'Enter' });
      return until(function () { return says() === 'Schedules' && !menu(); }, 3000, 'Schedules picked');
    })
    .then(function () { return until(function () { return document.activeElement === input(); }, 2000, 'the keyboard back in the box'); })
    .then(function () {
      check('it lists every schedule its line counted', rows().length === many.Schedules && many.Schedules > 3, rows().length + ' of ' + many.Schedules);
      check('with a way back', !!q('.ca-quick-scope-all'));
      key(input(), { key: 'Escape' });
      return until(function () { return says() === 'Everything'; }, 2000, 'Escape going back to everything');
    })
    .then(function () {
      check('Escape goes back to everything, the panel still up', sent('hide_quick').length === 0);
      return ['Todos', 'PRs', 'Bots', 'Dashboards', 'Boards'].reduce(function (p, name) {
        return p
          .then(open)
          .then(function () {
            lines().filter(function (l) { return q('.ca-picker-title', l).textContent === name; })[0].click();
            return until(function () { return says() === name && !menu(); }, 3000, name + ' picked');
          })
          .then(function () { check('and every one of ' + name, rows().length === many[name] && many[name] > 0, rows().length + ' of ' + many[name]); });
      }, Promise.resolve());
    })
    .then(function () {
      type(input(), 'Look at why the invoices are off');
      return until(function () { return rows().length === 0; }, 3000, 'a prompt that finds no board');
    })
    .then(function () {
      check('under a prompt that finds none it says so, with the type and the way back in sight', /No boards match/.test(q('.ca-quick-content').textContent) && says() === 'Boards' && !!q('.ca-quick-scope-all'), q('.ca-quick-content').textContent);
      check('and ⏎ is still Start’s', quickBox.lit());
      q('.ca-quick-scope-all').click();
      type(input(), 'release');
      return until(function () { return all('.ca-quick-glabel').some(function (g) { return g.textContent === 'Dashboards'; }); }, 4000, 'a search of everything finding a dashboard');
    })
    .then(function () {
      var heads = all('.ca-quick-glabel').map(function (g) { return g.firstChild.textContent; });
      check('a search of everything finds schedules and dashboards, after the rest', heads.indexOf('Schedules') >= 0 && heads.indexOf('Dashboards') > heads.indexOf('Schedules') && heads[0] === 'Sessions', heads.join(' | '));
      type(input(), 'release health');
      return until(function () { var on = q('.ca-quick-row.is-active'); return on && /Release health/.test(on.textContent); }, 4000, 'the dashboard selected');
    })
    .then(function () {
      key(input(), { key: 'Enter', code: 'Enter' });
      return until(function () { return sent('show_main').length === 1; }, 3000, 'the main window asked for it');
    })
    .then(function () {
      var to = sent('show_main')[0].reveal;
      check('⏎ shows it in the main window', to.kind === 'dashboard' && !!to.id && !!to.project && sent('hide_quick').length === 1, JSON.stringify(to));
    })
    .then(done, stopped);
})();
