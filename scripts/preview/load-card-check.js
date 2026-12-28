// Checks the fallback when the heartbeat can't read the ledger (LoadTag.tsx). With this machine
// strained, resting the pointer on "Machine strained" opens a card saying what strained means,
// its CPUs, memory and disk as bars with plain words under each, and how busy your other machines
// are (the Mac mini calm, the Studio away), with the quick panel's key for a calm one, nothing
// covering it; it goes when the pointer leaves. A Tab to the chip opens it too. With its disk
// almost full the chip says so instead; calm, with room on its disk, it's a gauge alone, which
// opens the same card. A linked machine's tag in Settings › Devices, a dialog drawn over the
// cards, has its numbers in a tooltip instead.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/load-card-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_PLATFORM=linux PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/load-card-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_GLASS=1 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/load-card-check.js
(function () {
  var disk = function (free, level) { return { free: free, size: 995e9, level: level }; };
  var strained = { level: 'strained', perCpu: 9, cpus: 10, cpuIdle: 5, memoryFree: 45, memoryShort: true, cpuLevel: 'strained', memoryLevel: 'busy', disk: disk(120e9, 'calm') };
  var calm = { level: 'calm', perCpu: 6, cpus: 10, cpuIdle: 60, memoryFree: 60, memoryShort: false, cpuLevel: 'calm', memoryLevel: 'calm', disk: disk(120e9, 'calm') };
  // This runs before the app's script: the board says this machine is strained.
  var board = null;
  mockInvoke({
    pulse: function () { return Promise.reject(new Error('Ledger unavailable')); },
    get_board: function (_, next) {
      return next().then(function (b) { b.load = strained; board = b; return b; });
    },
  });
  // The engine's next board, with this machine's load as `load`, once the usage bar shows it.
  var send = function (load, shown) {
    var b = JSON.parse(JSON.stringify(board));
    b.load = load;
    window.__emit('board', b);
    return until(function () { return !!chip() && shown(chip()); }, 3000).catch(function () {});
  };
  var gone = function () { return until(function () { return !card(); }, 3000).catch(function () {}); };

  var linux = window.__CODEALONG_PLATFORM__ === 'linux' || /\bLinux\b/.test(navigator.userAgent);
  var chip = function () { return q('.ca-statusbar-end .ca-load.is-bar'); };
  var card = function () { return q('.ca-loadcard'); };
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var leave = function (el) { el.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body })); };
  var machines = function () { return all('.ca-loadcard-machine').map(function (r) { return r.textContent.trim(); }); };

  say('load card check: waiting for the usage bar');
  until(function () { return !!chip() && calls('devices').length > 0; }, 20000, 'no Machine strained chip in the usage bar')
    .then(function () { return wait(500); })
    .then(function () {
      check('the chip says the machine is strained', /Machine strained/.test(chip().textContent), chip().textContent);
      check('no tooltip takes the card’s place', !chip().title, chip().title);
      enter(chip());
      return until(function () { return !!card(); }, 3000).catch(function () {});
    })
    .then(function () {
      var c = card();
      check('resting on the chip opens its card', !!c, 'no card');
      if (!c) return;
      check('it says this machine is strained and what that means', /This machine is strained/.test(c.textContent) && /everything on it waits/.test(c.textContent), c.textContent);
      var bars = all('.ca-loadcard .ca-loadbar').map(function (b) { return b.textContent; });
      check('it has a bar for its CPUs, memory and disk', bars.length === 3 && all('.ca-loadcard .ca-meter-track').length === 3, bars.join(' | '));
      check('its CPUs all in use, with what waits for them in plain words', /95%/.test(bars[0]) && /All 10 busy, 8 more tasks waiting for each/.test(bars[0]) && !!q('.ca-loadcard .ca-loadbar.is-critical[data-meter="cpu"]'), bars[0]);
      check('its memory getting short', /55%/.test(bars[1]) && /45% free, getting short/.test(bars[1]) && !!q('.ca-loadcard .ca-loadbar.is-warning[data-meter="memory"]'), bars[1]);
      check('and its disk', /88%/.test(bars[2]) && /120 GB free of 995 GB/.test(bars[2]), bars[2]);
      var r = c.getBoundingClientRect();
      var hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      check('nothing covers it', !!hit && c.contains(hit), hit ? hit.className : 'nothing there');
      var rows = machines();
      check('it says how busy your other machines are', rows.some(function (r) { return /Mac mini/.test(r) && /Calm/.test(r); }) && rows.some(function (r) { return /Studio/.test(r) && /Away/.test(r); }), rows.join(' | '));
      check('and the quick panel’s key for a calm one', /offers a calm one/.test(c.textContent) && c.textContent.indexOf(linux ? 'Ctrl+Shift+D' : '⇧⌘D') >= 0, c.textContent);
      leave(chip());
      return wait(600).then(function () { check('it goes when the pointer leaves', !card(), card() ? card().textContent : ''); });
    })
    .then(function () { return send(Object.assign({}, calm, { disk: disk(8.3e9, 'strained') }), function (c) { return /Disk almost full/.test(c.textContent); }); })
    .then(function () {
      // Calm, but its disk almost full: the chip says that.
      check('with its disk almost full the chip says so', /Disk almost full/.test(chip().textContent) && chip().classList.contains('is-strained'), chip().className + ' ' + chip().textContent);
      enter(chip());
      return until(function () { return !!card(); }, 3000).catch(function () {}).then(function () {
        var c = card();
        check('and its card is headed with it', !!c && /This machine’s disk is almost full/.test(c.textContent) && /8.3 GB free of 995 GB, almost full/.test(c.textContent), c ? c.textContent : 'no card');
        leave(chip());
        return gone();
      });
    })
    .then(function () { return send(calm, function (c) { return c.classList.contains('is-quiet'); }); })
    .then(function () {
      // Calm with room on its disk: a gauge alone, saying nothing until asked.
      var g = chip();
      check('calm, the usage bar has a gauge alone', !!g && g.classList.contains('is-quiet') && g.textContent.trim() === '' && !!g.querySelector('svg'), g ? g.className + ' "' + g.textContent + '"' : 'no gauge');
      // Glass gives the bar's alert chips a red tint and ring (glass.css): not this one.
      var look = g ? getComputedStyle(g) : null;
      check('with nothing of an alert’s look', !!look && look.boxShadow === 'none' && /^(transparent|rgba\(0, 0, 0, 0\))$/.test(look.backgroundColor), look ? look.backgroundColor + ' / ' + look.boxShadow : '');
      check('which names what it says for a screen reader', !!g && /This machine is calm/.test(g.getAttribute('aria-label') || ''), g ? g.getAttribute('aria-label') : '');
      enter(g);
      return until(function () { return !!card(); }, 3000).catch(function () {}).then(function () {
        var c = card();
        check('resting on it opens the same card', !!c && /This machine is calm/.test(c.textContent) && /About 4 of its 10 CPUs busy/.test(c.textContent) && all('.ca-loadcard .ca-loadbar').length === 3, c ? c.textContent : 'no card');
        check('without the quick panel’s offer, which is for a strained one', !!c && !/offers a calm one/.test(c.textContent), c ? c.textContent : '');
        leave(g);
        return gone().then(function () { return send(strained, function (c) { return /Machine strained/.test(c.textContent); }); });
      });
    })
    .then(function () {
      // From the keyboard: a Tab to the chip opens it, and leaving the chip puts it away.
      chip().focus();
      return until(function () { return !!card(); }, 3000).catch(function () {}).then(function () {
        check('a Tab to the chip opens its card', !!card() && document.activeElement === chip(), document.activeElement ? document.activeElement.className : '');
        chip().blur();
        return wait(600).then(function () { check('and it goes as the focus leaves', !card(), ''); });
      });
    })
    .then(function () {
      // Settings › Devices: the Mac mini's tag has a card of its own.
      q('.ca-side-config').click();
      return wait(400).then(function () {
        var nav = all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === 'Devices'; })[0];
        if (nav) nav.click();
        return until(function () { return all('.ca-settings .ca-ucard .ca-load').length > 0; }, 5000).catch(function () {});
      });
    })
    .then(function () {
      // Settings is a dialog, drawn over the cards: its tags keep a tooltip.
      var tag = all('.ca-settings .ca-ucard .ca-load')[0];
      check('a linked machine’s card in Settings has its load', !!tag && /Calm/.test(tag.textContent), tag ? tag.textContent : 'no tag');
      if (!tag) return;
      check('with its numbers in a tooltip', /Mac mini is calm: 30% of its 8 CPUs busy/.test(tag.title), tag.title);
      enter(tag);
      return wait(800).then(function () { check('and no card under the dialog', !card(), card() ? card().textContent : ''); });
    })
    .then(done, stopped);
})();
