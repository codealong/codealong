// Checks the machine's chip in the header of a session on another device (MachineChip.tsx): it says
// the machine's name and no more, a click opens its card beside it, inside the window, and its button
// asks the app for that machine's screen (screens.rs) and puts the card away; and Settings › Devices
// has the same button on the machine's card.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/machine-chip-check.js
(function () {
  localStorage.setItem('codealong.sessionRows', 'two');
  var row = function () { return all('.ca-lane.is-agent').filter(function (r) { var b = r.querySelector('.ca-devbadge'); return b && !b.classList.contains('is-away') && b.textContent.trim() === 'Mac mini'; })[0]; };
  var chip = function () { return q('.ca-sessinsp .ca-devbadge.is-button, .ca-insp-actions .ca-devbadge.is-button'); };
  var card = function () { return q('.ca-machinecard'); };
  var button = function (root) { return all('button', root).filter(function (b) { return b.textContent.trim() === 'Open screen sharing'; })[0]; };
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };

  say('machine chip check: waiting for a session on another device');
  until(row, 20000, 'no session of the connected device (run with PREVIEW_DEVICES)')
    .then(function (r) {
      ['mousedown', 'mouseup', 'click'].forEach(function (k) { r.dispatchEvent(new MouseEvent(k, { bubbles: true, cancelable: true, button: 0, detail: 1 })); });
      return until(chip, 5000, 'no chip in its header');
    })
    .then(function (c) {
      check('it says the machine and no more', c.textContent.trim() === 'Mac mini', c.textContent);
      c.click();
      return until(card, 1000, 'no card');
    })
    .then(function (at) {
      var r = at.getBoundingClientRect();
      check('its card is inside the window', r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && r.width > 0, [r.left, r.right, r.bottom].map(Math.round).join(' '));
      check('and says how it’s connected', /Connected on your tailnet/.test(at.textContent), at.textContent);
      var b = button(at);
      check('with a button for its screen', !!b && !b.disabled);
      b.click();
      return until(function () { return !card(); }, 2000, 'the card to go');
    })
    .then(function () {
      var asked = sent('open_screen');
      check('which asks the app for it', asked.length === 1 && asked[0].name === 'Mac mini' && asked[0].screen.host === 'sams-mac-mini.tail1234.ts.net', JSON.stringify(asked));
      q('.ca-side-config').click();
      return until(function () { return nav('Devices'); }, 5000, 'no Devices in Settings');
    })
    .then(function (n) {
      n.click();
      return until(function () { return all('.ca-settings .ca-ucard').filter(function (c) { return /^Mac mini/.test((c.querySelector('.ca-device-name') || {}).textContent || ''); })[0]; }, 3000, 'no card for it in Settings');
    })
    .then(function (c) {
      var b = button(c);
      check('Settings › Devices has the button too', !!b && !b.disabled);
      b.click();
      return until(function () { return sent('open_screen').length === 2; }, 2000, 'it to ask');
    })
    .then(function () {
      var off = all('.ca-settings .ca-ucard').map(button).filter(function (b) { return b && b.disabled; });
      check('off for one whose screen can’t be reached, saying why', off.length > 0 && !!off[0].title, off.map(function (b) { return b.title; }).join(' | ') || 'none');
    })
    .then(done, stopped);
})();
