// Checks a machine's card (MachineChip.tsx). The chip in the header of a session on another device
// says the machine's name and no more, and a click opens its card beside it, inside the window: how
// it's connected, its heartbeat and readings, asked of that machine alone, and a button that asks the
// app for its screen (screens.rs) and puts the card away. The chip on that session's row opens the
// same card as the pointer rests on it, and puts it away as that leaves. Settings › Devices has
// the button on the machine's card there.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/machine-chip-check.js
(function () {
  localStorage.setItem('codealong.sessionRows', 'two');
  var row = function () { return all('.ca-lane.is-agent').filter(function (r) { var b = r.querySelector('.ca-devbadge'); return b && !b.classList.contains('is-away') && b.textContent.trim() === 'Mac mini'; })[0]; };
  var chip = function () { return q('.ca-sessinsp .ca-devbadge.is-button, .ca-insp-actions .ca-devbadge.is-button'); };
  var card = function () { return q('.ca-machinecard'); };
  var button = function (root) { return all('button', root).filter(function (b) { return b.textContent.trim() === 'Open screen sharing'; })[0]; };
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var inside = function (at) { var r = at.getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && r.width > 0; };
  var box = function (at) { var r = at.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round).join(' '); };
  // Its heartbeat and readings, once the machine has answered.
  var reads = function (at, where) {
    return until(function () { return q('.ca-hovercard-head .ca-pulse', at) && /Tokens by model/.test(at.textContent); }, 5000, 'no heartbeat on its card ' + where).then(function () {
      check(where + ', its heartbeat is beside its name, with beats and its load’s glow', all('.ca-pulse-beat', at).length > 0 && !!q('.ca-pulse.is-calm .ca-ember', at));
      check(where + ', its load, network and calls are under it', /Calm/.test(at.textContent) && /48 KB\/s down1.2 MB\/s up/.test(at.textContent) && /calls\/min/.test(at.textContent), at.textContent);
      check(where + ', the card is inside the window with all of that', inside(at), box(at));
    });
  };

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
      check('its card is inside the window', inside(at), box(at));
      check('and says how it’s connected', /Connected on your tailnet/.test(at.textContent), at.textContent);
      return reads(at, 'from the header').then(function () { return at; });
    })
    .then(function (at) {
      check('asked of that machine alone', sent('device_pulse').concat(sent('device_pulse_card')).every(function (a) { return a.device === '9f8e7d6c5b'; }), JSON.stringify(sent('device_pulse')));
      var b = button(at);
      check('with a button for its screen', !!b && !b.disabled);
      b.click();
      return until(function () { return !card(); }, 2000, 'the card to go');
    })
    .then(function () {
      var asked = sent('open_screen');
      check('which asks the app for it', asked.length === 1 && asked[0].name === 'Mac mini' && asked[0].screen.host === 'sams-mac-mini.tail1234.ts.net', JSON.stringify(asked));
      // The row's chip: resting on it, not a click.
      row().querySelector('.ca-devbadge').dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      return until(card, 3000, 'no card from the row');
    })
    .then(function (at) {
      return reads(at, 'from a row').then(function () {
        var badge = row().querySelector('.ca-devbadge');
        check('with no tooltip of the row’s over it', badge.title === '' && badge.hasAttribute('title'));
        badge.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
        return until(function () { return !card(); }, 3000, 'the row’s card to go');
      });
    })
    .then(function () {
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
