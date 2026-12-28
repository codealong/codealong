// Has one session of the made-up Mac page you while its turn goes on, one on urgent work wait on
// you and another work, and one you made Loud ask you something, beside the one you moved to the top
// yourself (fixture.rs), for a
// screenshot of what goes ahead of the rest (raised.ts, ui/RaisedChips.tsx). What the engine lays
// over a session is laid over it here, in the board and in the bar's feed.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/urgent-init.js scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/urgent-init.js scripts/preview.sh waiting
// localStorage `codealong.urgentShow` names the one the main window shows in its panel: `paged`,
// `urgent`, `loud` or `top`; the notch opens on it too.
(function () {
  var MIN = 60e3;
  var now = Date.now();
  var paged = { at: now - 3 * MIN, kind: 'paged', went: 'sent', agent: true, note: 'Search is down since the deploy, and I need your go-ahead to roll it back' };
  var urgent = { at: now - 40 * MIN, kind: 'urgent', agent: true, note: 'Customers are being charged twice' };
  var yours = { at: now - 90 * MIN, kind: 'urgent' };
  var loud = { at: now - 60 * MIN, kind: 'loud' };
  var plan = {
    'claude:claude:search-filters': { title: 'Roll back the search deploy', paged: paged, raised: paged, excerpt: '`npm run deploy -- --status`' },
    'claude:claude:invoice-export': { title: 'Stop invoices charging twice', urgent: urgent, raised: urgent, excerpt: 'A retry can’t charge again now. Shall I refund the eleven orders it hit?' },
    'claude:claude:api-openapi': { title: 'Finish the API docs for the launch', urgent: yours, raised: yours },
    'claude:claude2:checkout-question': { loud: loud, raised: loud },
  };
  window.__AHEAD__ = { paged: 'claude:claude:search-filters', urgent: 'claude:claude:invoice-export', top: 'claude:claude:kestrel-hero', loud: 'claude:claude2:checkout-question' };
  var real = window.__TAURI_INTERNALS__.invoke;
  var laidOver = function (s) {
    var p = plan[s.key];
    return p ? Object.assign(s, p, { detail: p.paged ? p.paged.note : p.excerpt || s.detail }) : s;
  };
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var got = real(cmd, args, options);
    if (cmd === 'get_board') return got.then(function (b) { b.lanes.forEach(function (l) { l.sessions.forEach(laidOver); }); return b; });
    if (cmd !== 'bar_feed') return got;
    return got.then(function (f) {
      f.items.forEach(function (i) {
        laidOver(i);
        if (i.paged && i.group === 'working') Object.assign(i, { group: 'needs', status: 'needs', since: i.paged.at });
      });
      var rank = { needs: 0, unread: 1, working: 2 };
      var kind = function (r) { return !r ? 5 : r.kind === 'paged' ? 1 : r.kind === 'urgent' ? 2 : r.kind === 'loud' ? 3 : r.agent ? 4 : 0; };
      f.items.sort(function (a, b) { return rank[a.group] - rank[b.group] || kind(a.raised) - kind(b.raised) || a.since - b.since; });
      return f;
    });
  };
  var show = window.__AHEAD__[localStorage.getItem('codealong.urgentShow') || window.__URGENT_SHOW__ || 'paged'];
  var title = function () { var el = document.querySelector('.ca-sessinsp-title'); return el ? el.textContent : ''; };
  var wanted = (plan[show] || {}).title || { 'claude:claude:kestrel-hero': 'Redo the home page', 'claude:claude2:checkout-question': 'Decide' }[show];
  var tries = 0;
  var opened = false;
  var t = setInterval(function () {
    // The main window's row, the session on the notch's line, or in the waiting window, Next until it's there.
    var shape = document.querySelector('.ca-notch-shape');
    var row = document.querySelector('[id$="::' + show + '"]');
    var pill = document.querySelector('.ca-notch-body .ca-line [data-key="' + show + '"]');
    if (title().indexOf(wanted) === 0 || tries > 100) return clearInterval(t);
    if (row) row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    else if (pill) { if (!pill.classList.contains('is-shown')) pill.click(); }
    else if (shape && !opened && document.querySelector('.ca-notch-count')) { opened = true; shape.click(); }
    else if (title()) { tries += 1; window.dispatchEvent(new KeyboardEvent('keydown', { key: ']', code: 'BracketRight', metaKey: true, bubbles: true })); }
  }, 150);
})();
