// Checks the heartbeat in the main window's status bar (Pulse.tsx). One control shows calls
// and machine load at the far right by default. With the stub's beats
// (fake-tauri.js `samplePulse`) it draws beats on its line, each in its account's color in the
// Analytics window (`--chart-N`), and they move, by a run on their strip that the browser plays,
// the page drawing them again only for a reading, not for each step. Resting on it opens a card over it, inside the
// window and covered by nothing, that says its beats a minute, the last hour's tokens by model, the
// last hour and day at API prices, the busiest session and what the writing comes to for fun; a
// click on the session asks the main window to show it. A click on the heartbeat opens the
// Analytics window. Settings no longer lists it as an experiment.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/pulse-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=980,700 PREVIEW_PLATFORM=linux PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/pulse-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/pulse-check.js
(function () {
  var pulse = function () { return q('.ca-statusbar-end .ca-pulse'); };
  var card = function () { return q('.ca-pulsecard'); };
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };
  var beats = function () { return all('.ca-pulse-beat'); };
  var texts = function (of) { return Array.from(card().querySelectorAll(of)).map(function (el) { return el.textContent; }); };
  var LONG = 'openrouter/northwind-labs/kestrel-4.5-thinking-preview-20261201';

  say('pulse check: waiting for the heartbeat');
  // The beats take their colors from the accounts' order, which comes with the usage chips: until
  // those are in, every beat wears Other's.
  var accounts = function () { var el = q('.ca-statusbar-accts'); return el ? el.children.length : 0; };
  until(function () { return !!pulse() && calls('pulse').length > 0 && beats().length > 0 && accounts() > 0; }, 20000, 'no heartbeat with beats in the status bar')
    .then(function () {
      var end = q('.ca-statusbar-end');
      check('the heartbeat ends the bar, with the machine’s glow', end.lastElementChild === pulse() && !!pulse().querySelector('.ca-ember') && !end.querySelector('.ca-load.is-bar'), end.innerHTML.slice(0, 150));
      check('the old refresh button is gone', !end.querySelector('[aria-label="Refresh usage"]'), end.innerHTML.slice(0, 150));
      var r = pulse().getBoundingClientRect();
      var bar = q('.ca-statusbar').getBoundingClientRect();
      var waves = all('.ca-pulse-wave').map(function (w) { return w.getAttribute('d'); });
      check('the pulse stays 116px wide with one connected line, drawn again in the load’s color for its arm', r.width === 116 && waves.length === 2 && waves[0] === waves[1] && waves[0].includes('C'), JSON.stringify({ width: r.width, waves: waves.length }));
      var line = q('.ca-pulse-trace').getBoundingClientRect();
      var dot = q('.ca-ember circle').getBoundingClientRect();
      check('and the line ends in the middle of the dot', dot.width > 4 && Math.abs(line.right - dot.left - dot.width / 2) < 0.05 && Math.abs(line.top + line.height / 2 - dot.top - dot.height / 2) < 0.05, JSON.stringify({ line: line, dot: dot }));
      check('in the bar’s far right corner, inside its height', r.right <= window.innerWidth && window.innerWidth - r.right <= 24 && r.top >= bar.top && r.bottom <= bar.bottom, JSON.stringify({ pulse: r, bar: bar, width: window.innerWidth }));
      var strokes = beats().map(function (p) { return p.style.stopColor; });
      check('each beat is in its account’s color', strokes.every(function (s) { return /^var\(--(chart-\d|line-strong)\)$/.test(s); }), strokes.join(' '));
      check('and drawn in a color, not the line’s', getComputedStyle(beats()[0]).stopColor !== getComputedStyle(pulse().querySelector('stop:not(.ca-pulse-beat)')).stopColor, getComputedStyle(beats()[0]).stopColor);
      check('it says its rate and machine load to a screen reader', /^Heartbeat: [\d,]+ model calls? a minute, [\d.,]+ tokens a second\. This machine is (calm|busy|strained)\b.*\. Show Analytics$/.test(pulse().getAttribute('aria-label')), pulse().getAttribute('aria-label'));
      var strip = q('.ca-pulse-strip');
      var runs = strip.getAnimations();
      check('the browser moves its beats, by a run on their strip', runs.length === 1 && runs[0].playState === 'running', runs.map(function (r) { return r.playState; }).join(' ') || 'no run');
      var apart = function () { return Math.abs(strip.getBoundingClientRect().left - q('.ca-pulse-arm .ca-pulse-strip').getBoundingClientRect().left); };
      var from = strip.getBoundingClientRect().left;
      var asked = calls('pulse').length;
      var redraws = 0;
      var seen = new MutationObserver(function () { redraws++; });
      seen.observe(q('.ca-pulse-trace'), { subtree: true, childList: true, attributes: true, characterData: true });
      // 4.7 pixels a second: three take a moment, and a page drawing every step would draw tens of times.
      return until(function () { return from - strip.getBoundingClientRect().left >= 3; }, 5000).catch(function () {}).then(function () {
        seen.disconnect();
        var moved = from - strip.getBoundingClientRect().left;
        var readings = calls('pulse').length - asked;
        check('and its beats move', moved >= 3, moved + ' px');
        check('with the arm in step', apart() < 0.01, apart() + ' px');
        // Each reading can draw once, and a run that ends lays the strip out again.
        check('drawn again only for a reading, not for each step', redraws <= readings + 1, JSON.stringify({ redraws: redraws, readings: readings }));
      });
    })
    .then(function () {
      enter(pulse());
      return until(function () { return !!card() && /last hour/.test(card().textContent); }, 5000).catch(function () {});
    })
    .then(function () {
      var c = card();
      check('resting on it opens its card, with the last hour', !!c && /last hour/.test(c.textContent), c ? c.textContent : 'no card');
      if (!c) return;
      var text = c.textContent;
      check('the same card shows the machine and its readings', /Machine load/.test(text) && c.querySelectorAll('.ca-loadbar').length >= 2 && !q('.ca-loadcard'), text);
      var net = c.querySelector('.ca-pulse-network');
      check('and how fast it receives and sends, with no bar', !!net && net.textContent === 'Network4.2 MB/s down310 KB/s up' && !net.querySelector('.ca-meter-track'), net ? net.textContent : 'no network');
      var track = c.querySelector('.ca-loadbar .ca-meter-track').getBoundingClientRect();
      var note = c.querySelector('.ca-loadbar-detail').getBoundingClientRect();
      check('in line with the bars over it', !!net && Math.abs(net.children[1].getBoundingClientRect().left - track.left) < 1 && Math.abs(net.children[2].getBoundingClientRect().right - note.right) < 1, net ? net.children[1].getBoundingClientRect().left + ' ' + track.left : '');
      check('it says its beats a minute and how fast it writes', /[\d,]+ calls\/min/.test(text) && /tokens\/s/.test(text), text);
      check('the last hour and day at API prices', /\$38\.42 the last hour, \$612\.50 the last day/.test(text), text);
      check('and for fun, the typists and War and Peace', /people typing flat out/.test(text) && /War and Peace \d+ times over/.test(text), text);
      var r = c.getBoundingClientRect();
      var p = pulse().getBoundingClientRect();
      check('over the heartbeat, inside the window', r.bottom <= p.top + 1 && r.left >= 0 && r.right <= window.innerWidth && r.top >= 0, JSON.stringify({ card: r, pulse: p }));
      var hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      check('nothing covers it', !!hit && c.contains(hit), hit ? hit.className : 'nothing there');
      check('the hour’s tokens by model, with the rest as Other', /Tokens by modelWritten in the last hour/.test(text) && texts('.ca-pulse-modelname').join() === 'Opus 5.5,gpt-6.3,Haiku 5.5,Other' && texts('.ca-pulse-tokens').join() === '812K,203K,68K,46.8K', text);
      check('and nothing of plan usage', !/plan usage|allowance/i.test(text), text);
      var fills = all('.ca-pulse-models .ca-meter-fill').map(function (f) { return Math.round(100 * f.offsetWidth / f.parentElement.offsetWidth); });
      check('each with a bar for its share', fills.length === 4 && Math.abs(fills[0] - 72) <= 2 && fills[0] > fills[1] && fills[1] > fills[2] && fills[2] >= fills[3], fills.join(' '));
      var parts = all('.ca-pulse-models .ca-meter-fill').map(function (f) { return Array.from(f.children); });
      var inks = parts.map(function (p) { return p.map(function (i) { return i.style.background; }); });
      check('in the colors of the accounts that wrote it, as the beats are', inks.every(function (p) { return p.length > 0 && p.every(function (s) { return /^var\(--(chart-\d|line-strong)\)$/.test(s); }); }) && inks[0][0] === 'var(--chart-1)' && inks[0][0] !== inks[1][0], JSON.stringify(inks));
      check('a part for each of them, filling the bar', inks[0].length === 2 && parts.every(function (p) { var f = p[0].parentElement.getBoundingClientRect(); return p[0].getBoundingClientRect().left === f.left && Math.abs(p[p.length - 1].getBoundingClientRect().right - f.right) < 0.5; }), JSON.stringify(inks));
      mockInvoke({
        pulse_card: function (_, next) {
          return next().then(function (was) { return Object.assign({}, was, { models: [Object.assign({}, was.models[0], { key: LONG })].concat(was.models.slice(1)) }); });
        },
      });
      return until(function () { return texts('.ca-pulse-modelname')[0] === LONG; }, 8000).catch(function () {});
    })
    .then(function () {
      var c = card();
      if (!c) return;
      var name = c.querySelector('.ca-pulse-modelname');
      var tokens = c.querySelector('.ca-pulse-tokens').getBoundingClientRect();
      var bar = c.querySelector('.ca-pulse-models .ca-meter-track').getBoundingClientRect();
      check('a long name is cut short, and says all of itself on hover', name.scrollWidth > name.clientWidth && name.title === LONG, name.textContent + ' ' + name.clientWidth + ' of ' + name.scrollWidth);
      check('leaving its bar and its count whole', c.scrollWidth <= c.clientWidth && bar.width >= 40 && bar.left >= name.getBoundingClientRect().right && tokens.left >= bar.right && tokens.right <= c.getBoundingClientRect().right, JSON.stringify({ bar: bar, tokens: tokens }));
      var text = c.textContent;
      var details = c.querySelector('details');
      check('a compact card before opening the details', !!details && !details.open, text);
      if (details) details.querySelector('summary').click();
      var session = q('.ca-pulsecard-session');
      check('it names the busiest session', !!session && session.textContent.trim().length > 0, session ? session.textContent : 'none');
      if (!session) return;
      session.click();
      return until(function () { return !!last('show_main') && !card(); }, 3000).catch(function () {}).then(function () {
        var asked = last('show_main');
        var reveal = asked ? asked.reveal : null;
        check('a click on it asks the main window to show it', !!reveal && reveal.kind === 'session' && !!reveal.key, JSON.stringify(reveal));
        check('and the card goes', !card(), '');
      });
    })
    .then(async function () {
      q('.ca-side-config').click();
      var section = await until(function () {
        return all('.ca-settings-nav button').find(function (b) { return b.textContent.trim() === 'Experimental'; });
      }, 5000, 'Settings › Experimental');
      section.click();
      await until(function () { return q('.ca-settings-pane .ca-settings-experiment'); }, 5000, 'the experiment switches');
      var labels = all('.ca-settings-experiment > span').map(function (s) { return s.textContent; });
      check('Heartbeat is absent from Experimental', labels.includes('Boards') && !labels.includes('Heartbeat'), labels.join(', '));
      q('.ca-settings [aria-label="Close"]').click();
      await until(function () { return !q('.ca-settings'); }, 3000, 'Settings closed');
    })
    .then(function () {
      pulse().click();
      return until(function () { return !!q('.ca-usage'); }, 5000).catch(function () {});
    })
    .then(function () {
      check('a click on the heartbeat opens the Analytics window', !!q('.ca-usage') && calls('token_report').length > 0, '');
    })
    .then(done, stopped);
})();
