// Checks what goes ahead of the rest (raised.ts, ui/RaisedChips.tsx, lanes.ts `byRaise`, menus.ts
// `sessionActions`): one that paged you while its turn goes on is first under Needs you, with a
// Paged you chip saying when and why, and its header says why in full; urgent work whose turn
// ended comes right after the one you moved to the top under Your turn, and shows while it works;
// Back in line in the paged one's menu takes its page up, and it's with what's working again;
// Urgent is in a session's menu, checked, only while its work is, and clears it; and Loud, in any
// session's, makes it Loud and quiet no more.
// @fixture-run: PREVIEW_INIT=scripts/preview/urgent-init.js PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/urgent-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_PLATFORM=linux PREVIEW_INIT=scripts/preview/urgent-init.js PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/urgent-check.js
(function () {
  // The chips are a two-line row's; a one-line row says the same words at its end (rowWords.test.ts).
  localStorage.setItem('codealong.sessionRows', 'two');
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var at = window.__AHEAD__;
  var row = function (key) { return document.querySelector('[id$="::' + key + '"]'); };
  var chip = function (key, kind) { var r = row(key); return r ? r.querySelector('.ca-aheadchip.is-' + kind) : null; };
  var head = function (kind) { return document.querySelector('.ca-sessinsp-links .ca-aheadchip.is-' + kind); };
  var title = function () { var t = document.querySelector('.ca-sessinsp-title'); return t ? t.textContent : ''; };
  var above = function (a, b) { return !!a && !!b && !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING); };
  var rows = function () { return Array.prototype.slice.call(document.querySelectorAll('[id^="row-"][id*="::"]')); };
  // The row right after one, in the list as it shows.
  var after = function (key) { var all = rows(); return all[all.indexOf(row(key)) + 1]; };
  var asked = function (cmd) { return calls(cmd).map(function (c) { return c[1]; }); };
  var docs = 'claude:claude:api-openapi';
  var plain;

  say('urgent check: waiting for the paged session');
  until(function () { return title() === 'Roll back the search deploy' && row(at.urgent) && row(at.top); }, 20000, 'the paged session to show')
    .then(function () { return wait(300); })
    .then(function () {
      var c = chip(at.paged, 'paged');
      check('one that paged you says so', !!c && c.textContent === 'Paged you', c ? c.textContent : 'no chip');
      check('with when and why under the pointer', !!c && /^Paged you 3m ago: Search is down since the deploy/.test(c.title), c ? c.title : '');
      check('with an icon, so it isn’t color alone', !!c && !!c.querySelector('svg'));
      check('and is first in the list, though its turn goes on', rows()[0] === row(at.paged), rows()[0] ? rows()[0].id : '');
      var why = document.querySelector('.ca-sessinsp-links .ca-aheadchip.is-paged .ca-aheadchip-why');
      check('its header says why', !!why && /go-ahead to roll it back$/.test(why.textContent), why ? why.textContent : 'no why');
      check('and it can still be stopped, as one at work can', !!document.querySelector('.ca-sessinsp [aria-label^="Stop"]'));
      var u = chip(at.urgent, 'urgent');
      check('urgent work says so', !!u && u.textContent === 'Urgent' && /^Urgent, its agent says: Customers are being charged twice\./.test(u.title), u ? u.title : 'no chip');
      check('right after the one you moved to the top', after(at.top) === row(at.urgent), after(at.top) ? after(at.top).id : '');
      check('and shows while it works', !!chip(docs, 'urgent') && /^Urgent, you said\./.test(chip(docs, 'urgent').title));
      return menuOf(row(at.paged));
    })
    .then(function (labels) {
      check('its menu puts it back in line', labels.indexOf('Back in line') >= 0 && labels.indexOf('Move to top') < 0, labels.join(' | '));
      menuItem('Back in line')();
      return until(function () { return asked('raise_sessions').length === 1; }, 3000, 'Back in line asking the engine').then(function () { return wait(150); });
    })
    .then(function () {
      var a = asked('raise_sessions')[0];
      check('which asks the engine to', a.keys[0] === at.paged && a.raised === false, JSON.stringify(a));
      check('its chip goes at once', !chip(at.paged, 'paged') && !head('paged'));
      check('and it’s with what’s working', above(row(at.urgent), row(at.paged)));
      return menuOf(row(at.urgent));
    })
    .then(function (labels) {
      check('urgent work is where it belongs, so it can still be moved up', labels.indexOf('Move to top') >= 0 && labels.indexOf('Urgent ✓') === labels.indexOf('Move to top') + 1, labels.join(' | '));
      menuItem('Urgent ✓')();
      return until(function () { return asked('urgent_sessions').length === 1; }, 3000, 'clearing it asking the engine').then(function () { return wait(150); });
    })
    .then(function () {
      var a = asked('urgent_sessions')[0];
      check('Urgent, checked, clears it', a.keys[0] === at.urgent && a.urgent === false, JSON.stringify(a));
      check('its chip goes at once', !chip(at.urgent, 'urgent'));
      plain = rows().filter(function (r) { return !r.querySelector('.ca-aheadchip'); })[0];
      return menuOf(plain);
    })
    .then(function (labels) {
      check('any other has no Urgent, and Loud after Quiet', !labels.some(function (l) { return /^Urgent/.test(l); }) && labels.indexOf('Loud') === labels.indexOf('Quiet') + 1, labels.join(' | '));
      menuItem('Loud')();
      return until(function () { return asked('loud_sessions').length === 1; }, 3000, 'making one Loud asking the engine').then(function () { return wait(150); });
    })
    .then(function () {
      var a = asked('loud_sessions')[0];
      check('which makes it Loud', plain.id.slice(-a.keys[0].length) === a.keys[0] && a.loud === true, JSON.stringify(a));
      var c = chip(a.keys[0], 'loud');
      check('its chip at once, with its icon', !!c && c.textContent === 'Loud' && !!c.querySelector('svg') && /^Loud: it goes ahead/.test(c.title), c ? c.title : 'no chip');
      return menuOf(row(a.keys[0]));
    })
    .then(function (labels) {
      check('and its menu has it checked', labels.indexOf('Loud ✓') >= 0, labels.join(' | '));
      menuItem('Quiet')();
      return until(function () { return asked('quiet_sessions').length === 1; }, 3000, 'quieting it asking the engine').then(function () { return wait(150); });
    })
    .then(function () {
      var a = asked('quiet_sessions')[0];
      check('quieted, it’s Loud no more', a.quiet === true && !chip(a.keys[0], 'loud'), JSON.stringify(a));
    })
    .catch(function (e) { check('ran', false, String(e) + ' at ' + title()); })
    .then(done);
})();
