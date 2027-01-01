// Checks the + at the left of a message box's foot (AttachButton.tsx): in the box of a session on
// another device it's first there, its icon in line with the words above and level with what's beside
// it; the files picked with it show in the strip over the words, the box keeping its foot on one
// line, and go with the message as a paste's do. New session's box has it in the same place. The
// foot's dropdowns are their words alone, with no down arrow (ModelMenu.tsx `BoxChip`).
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/attach-button-check.js
(function () {
  localStorage.setItem('codealong.sessionRows', 'two');
  localStorage.removeItem('codealong.draft.new');
  mockInvoke({ pick_files: ['/tmp/Crash report.log', '/tmp/plan.pdf'] });
  var fire = function (el, type) { el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, detail: 1 })); };
  var theirs = function () { return all('.ca-lane.is-agent').filter(function (r) { return !r.classList.contains('is-away') && !!r.querySelector('.ca-devbadge'); })[0]; };
  var field = function () { return q('.ca-sessinsp .ca-composer > .ca-composer-field'); };
  var plus = function () { return field() && q('button[aria-label="Attach files"]', field()); };
  var box = function () { return q('textarea', field()); };
  var middle = function (el) { var r = el.getBoundingClientRect(); return (r.top + r.bottom) / 2; };
  var strip = function () { return q('.ca-imgstrip', field()); };
  // Where it is in its box: from the box's left and up from its foot.
  var place = function () {
    var f = field().getBoundingClientRect();
    var p = plus().getBoundingClientRect();
    return [Math.round(p.left - f.left), Math.round(f.bottom - p.bottom)].join(' / ');
  };
  var at = '';

  say('attach button check: waiting for a session on another device');
  until(theirs, 20000, 'no session of a connected device (run with PREVIEW_DEVICES)')
    .then(function (r) {
      ['mousedown', 'mouseup', 'click'].forEach(function (k) { fire(r, k); });
      return until(function () { return plus() && q('.ca-composer-buttons > .ca-devbadge', field()); }, 5000, 'no + in its box');
    })
    .then(function (badge) {
      var who = q('.ca-composer-who', field());
      check('it’s first in the box’s foot', who.firstElementChild === plus(), who.firstElementChild.className);
      var words = box().getBoundingClientRect().left + parseFloat(getComputedStyle(box()).paddingLeft);
      // The + is drawn 5 of 24 parts in from its icon's edge.
      var icon = q('svg', plus()).getBoundingClientRect();
      var drawn = icon.left + (icon.width * 5) / 24;
      check('in line with the words above', Math.abs(drawn - words) <= 2, Math.round(drawn * 10) / 10 + ' / ' + words);
      check('level with the rest of the foot', Math.abs(middle(plus()) - middle(badge)) <= 1, middle(plus()) + ' / ' + middle(badge));
      at = place();
      plus().click();
      return until(strip, 3000, 'the files picked');
    })
    .then(function () {
      check('the files picked are over the words', /Crash report\.log/.test(strip().textContent) && /plan\.pdf/.test(strip().textContent), strip().textContent);
      check('each kept once', calls('import_attachment').length === 2, calls('import_attachment').length);
      check('the box’s foot stays as it was', place() === at, place() + ' / ' + at);
      q('.ca-composer-send[aria-label="Send"]', field()).click();
      return until(function () { return calls('send_to_session').length > 0; }, 3000, 'the message sent');
    })
    .then(function () {
      var text = calls('send_to_session')[0][1].text;
      check('they go with the message', /^\[Crash report\.log\]\(files\/\S+\)\n\[plan\.pdf\]\(files\/\S+\)$/.test(text), text);
      check('and leave the box', !strip());
      q('.ca-win-bar-group [aria-label="New session"]').click();
      return until(function () { return q('.ca-newsess') && plus(); }, 5000, 'no + in New session’s box');
    })
    .then(function () {
      check('New session’s is where a session’s is', place() === at, place() + ' / ' + at);
      // The down arrow's own line (icons.ts `chevron-down`); Send's has a button of its own.
      var chips = all('button[data-picker-trigger]', field());
      check('the dropdowns beside it have no down arrow', chips.length > 0 && !chips.some(function (c) { return !!q('path[d="M6 9l6 6l6 -6"]', c); }), chips.map(function (c) { return c.textContent; }).join(' | '));
    })
    .then(done, stopped);
})();
