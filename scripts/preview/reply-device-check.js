// Checks the reply box of a session on another device (SessionReply.tsx, DeviceBadge.css): the foot
// of its box says which device, as the device's colored square and its name with no chip around
// them, since nothing else down there is a chip, level with the account beside it; the same
// device's badge on the session's row keeps its chip.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/reply-device-check.js
(function () {
  // This is on a two-line row: one line leaves it to the panel (RowEnd.tsx).
  localStorage.setItem('codealong.sessionRows', 'two');
  var fire = function (el, type) { el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, detail: 1 })); };
  var row = function () { return all('.ca-lane.is-agent').filter(function (r) { return !r.classList.contains('is-away') && !!r.querySelector('.ca-devbadge'); })[0]; };
  var badge = function () { return q('.ca-composer-buttons > .ca-devbadge'); };
  var account = function () { return q('.ca-composer-buttons .ca-modelmenu-chip, .ca-composer-buttons .ca-modelmenu-said'); };
  var middle = function (el) { var r = el.getBoundingClientRect(); return (r.top + r.bottom) / 2; };
  var clear = function (el) { var c = getComputedStyle(el).backgroundColor; return c === 'transparent' || /^rgba\(.*,\s*0\)$/.test(c); };

  say('reply device check: waiting for a session on another device');
  until(row, 20000, 'no session of a connected device (run with PREVIEW_DEVICES)')
    .then(function (r) {
      ['mousedown', 'mouseup', 'click'].forEach(function (k) { fire(r, k); });
      return until(badge, 5000, 'no device in its box');
    })
    .then(function (b) {
      var onRow = row().querySelector('.ca-devbadge');
      check('the box says the session’s device', b.textContent.trim() === onRow.textContent.trim(), b.textContent + ' / ' + onRow.textContent);
      var dot = b.querySelector('.ca-labeldot');
      check('with its colored square', !!dot && /\bis-\w+/.test(dot.className) && !clear(dot), dot ? dot.className : 'none');
      check('and no chip around it', clear(b), getComputedStyle(b).backgroundColor);
      check('the row’s badge keeps its chip', !clear(onRow), getComputedStyle(onRow).backgroundColor);
      var a = account();
      check('level with the account beside it', !!a && Math.abs(middle(b) - middle(a)) <= 1, a ? Math.round(middle(b)) + ' / ' + Math.round(middle(a)) : 'no account');
    })
    .then(done, stopped);
})();
