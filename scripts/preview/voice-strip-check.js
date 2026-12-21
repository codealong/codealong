// Checks a listening session's strip over its box (ui/Listening.tsx `LiveStrip`), drawn as a call
// is, here for a bot's session: who listens (the bot's face and name), that it's listening and to
// what, and for how long on a clock that goes on by the second; what's heard as captions, with
// neither when nor who said it, the words still being said in a line of their own; a wave of how
// loud it is now, a line along its middle while nothing's heard, standing up in its middle green
// for the others and blue for you, with nothing at its ends however long it's loud (not a history
// that scrolls), lying down again once it's quiet, and drawn where things stand as soon as its
// window shows again after being hidden; the dot that says it's on, not cut off; a height
// that stays whatever comes in;
// as wide as the message box under it, with the panel beside the list and expanded to the window,
// the box raised off the conversation on a shadow as the card is, neither with an outline; Notes,
// which shows the notes it keeps; a panel too short for it all scrolling as a whole, rather than
// cutting the box and Stop off at its foot; and Stop, which asks the engine to stop its listening.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/voice-strip-check.js
(function () {
  // The made-up Mac's session that Security obligations, a bot, works in (fake-tauri.js `withBots`).
  var key = 'claude:claude:api-openapi';
  window.__PREVIEW_VOICE__ = true;
  window.__BOTS__ = {};
  window.__LISTENS__ = key;
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  var strip = function () { return q('.ca-sessinsp .ca-live'); };
  var text = function (sel) { var el = q(sel, strip()); return el ? el.textContent.trim() : ''; };
  var captions = function () { return all('.ca-live-line:not(.is-live):not(.is-aside)', strip()).map(function (l) { return l.textContent; }); };
  var saying = function () { return all('.ca-live-line.is-live', strip()).map(function (l) { return l.textContent; }).join(' | '); };
  // The wave at `along` of its width, two dots up from its middle (Listening.tsx `drawWave`): what
  // color it is lit, 'field' when it isn't. What's heard now is in the middle (`latest`).
  var wave = function (along) {
    var c = q('canvas.ca-live-wave', strip());
    var dpr = c.width / c.clientWidth;
    var x = Math.round(c.clientWidth * along * dpr);
    var y = Math.round((Math.round(c.clientHeight / 2) - 10) * dpr);
    var px = c.getContext('2d').getImageData(x - 3 * dpr, y - 1, 6 * dpr, 3).data;
    var best = [0, 0, 0, 0];
    for (var i = 0; i < px.length; i += 4) if (px[i + 3] > best[3]) best = [px[i], px[i + 1], px[i + 2], px[i + 3]];
    if (best[3] < 40) return 'field';
    if (best[1] > best[0] + 40 && best[1] > best[2]) return 'green';
    if (best[2] > best[0] + 40 && best[2] > best[1]) return 'blue';
    return 'field';
  };
  var latest = function () { return wave(0.5); };
  // How loud `who` is, said ten times a second as the engine does, until the wave's latest column
  // is lit as `shown`.
  var loud = function (who, level, shown, what) {
    var tick = setInterval(function () { window.__emit('hearing-level', { session: key, who: who, level: level }); }, 100);
    return until(function () { return latest() === shown; }, 3000, what).then(function (v) { clearInterval(tick); return v; }, function (e) { clearInterval(tick); throw e; });
  };
  // What's heard, then until the strip draws what it should show for it.
  var hearing = function (h, shown, what) { window.__emit('hearing', Object.assign({ session: key }, h)); return until(shown, 2000, what); };
  var height = 0;
  var field = function () { return q('.ca-sessinsp .ca-composer > .ca-composer-field'); };
  // How far the card's sides are from the box's, in px: none, as the cards docked over it.
  var offBox = function () {
    var c = strip().getBoundingClientRect();
    var f = field().getBoundingClientRect();
    return Math.max(Math.abs(c.left - f.left), Math.abs(c.right - f.right));
  };

  until(function () { return q('[id$="::' + key + '"]'); }, 20000, 'the bot’s row')
    .then(function (row) {
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return until(function () { return strip() && captions().length === 2; }, 5000, 'its strip, with what its session hasn’t been told yet');
    })
    .then(function () {
      var face = q('.ca-live-face', strip());
      check('it says who listens: the bot, by its name and its face', text('.ca-live-name') === 'Security obligations' && !!q('.ca-emblem', face) && !face.classList.contains('is-plain'), text('.ca-live-name') + ' / ' + face.outerHTML.slice(0, 120));
      check('that it’s listening, and to what', text('.ca-live-title') === 'Listening' && text('.ca-live-hears') === 'You and this Mac’s audio', text('.ca-live-state'));
      check('and for how long', /^4:\d\d$/.test(text('.ca-live-clock')), text('.ca-live-clock'));
      check('what’s heard shows as captions, without when or who said it', captions().join(' / ') === 'Could Dana join us Thursday? / I’ll ask her today.' && !q('.ca-heard-who, .ca-heard-at', strip()), captions().join(' / '));
      check('with nothing heard, the wave is a line along its middle', latest() === 'field', latest());
      // The dot's ring, 3px round it, isn't cut off by its row.
      var on = q('.ca-live-on', strip()).getBoundingClientRect();
      var row = q('.ca-live-state', strip());
      check('the dot that says it’s on is whole', getComputedStyle(row).overflow === 'visible' && on.left - 3 >= q('.ca-live-who', strip()).getBoundingClientRect().left - 0.5, getComputedStyle(row).overflow + ', ' + on.left);
      check('its notes and Stop are on the wave', !!q('.ca-live-wave', strip()) && !!q('.ca-live-controls .ca-live-btn[aria-label="Notes"]', strip()) && !!q('.ca-live-controls .ca-live-btn.is-stop', strip()));
      check('it’s as wide as the message box under it', offBox() < 1, offBox() + 'px off');
      check('which stands on a shadow, as the card does', getComputedStyle(field()).boxShadow !== 'none' && getComputedStyle(field()).boxShadow === getComputedStyle(strip()).boxShadow, getComputedStyle(field()).boxShadow);
      // Neither has an outline but the shadow's own faint edge: no border to be seen.
      var outlined = function (el) { var st = getComputedStyle(el); return parseFloat(st.borderTopWidth) > 0 && st.borderTopColor !== 'rgba(0, 0, 0, 0)'; };
      check('and neither has an outline of its own', !outlined(strip()) && !outlined(field()), getComputedStyle(strip()).borderTopColor + ' / ' + getComputedStyle(field()).borderTopColor);
      height = strip().getBoundingClientRect().height;
      var was = text('.ca-live-clock');
      return until(function () { return text('.ca-live-clock') !== was; }, 2500, 'the strip’s clock to tick within two seconds');
    })
    .then(function () {
      check('how long it’s listened goes on by the second', true);
      return hearing({ who: 'Them', text: 'and one more' }, function () { return saying() === 'and one more'; }, 'the words being said');
    })
    .then(function () {
      check('words being said are a line of their own', saying() === 'and one more', saying());
      return hearing({ line: 9, said: '[14:05:00] Them: And one more thing.' }, function () { return captions().pop() === 'And one more thing.'; }, 'the words settled');
    })
    .then(function () {
      check('settled, they’re a caption', saying() === '' && captions().pop() === 'And one more thing.', captions().join(' / '));
      return loud('Them', 0.08, 'green', 'the wave standing up for the others');
    })
    .then(function () {
      check('the others heard, the wave stands up green in its middle', true);
      // Loud all the while it took to stand up: at its ends, still nothing, as it isn't a history.
      check('what was heard a second ago and more isn’t drawn at its ends', wave(0.06) === 'field' && wave(0.94) === 'field', wave(0.06) + ', ' + wave(0.94));
      return loud('You', 0.08, 'blue', 'the wave standing up for you');
    })
    .then(function () {
      check('you heard, it stands up blue', true);
      window.__emit('hearing-level', { session: key, who: 'You', level: 0 });
      return until(function () { return latest() === 'field'; }, 3000, 'the wave lying down');
    })
    .then(function () {
      check('quiet again, it lies down', true);
      // Hidden, it keeps count but draws nothing; shown again, it draws at once, not at its next
      // tick, which a quiet that began while it was hidden would never come to.
      // Gone by the loudness said, not by a time: the wave ticks on the same clock as what's said
      // here, so a busy page that holds one back holds the other back too.
      Object.defineProperty(document, 'hidden', { configurable: true, get: function () { return true; } });
      var said = 0;
      return new Promise(function (resolve) {
        var tick = setInterval(function () {
          window.__emit('hearing-level', { session: key, who: 'Them', level: 0.08 });
          if (++said === 6) {
            clearInterval(tick);
            resolve();
          }
        }, 100);
      }).then(function () {
        var hidden = latest();
        delete document.hidden;
        document.dispatchEvent(new Event('visibilitychange'));
        check('hidden, it draws nothing; shown again, it draws where things stand at once', hidden === 'field' && latest() === 'green', hidden + ' then ' + latest());
        window.__emit('hearing-level', { session: key, who: 'Them', level: 0 });
        return until(function () { return latest() === 'field'; }, 3000, 'the wave lying down again');
      });
    })
    .then(function () {
      var more = Promise.resolve();
      for (var n = 10; n < 20; n++) {
        (function (n) {
          var said = 'Line ' + n + ' of what was said, long enough that it goes onto a second line in a strip as narrow as this one.';
          more = more.then(function () { return hearing({ line: n, said: '[14:05:' + n + '] You: ' + said }, function () { return captions().pop() === said; }, 'line ' + n); });
        })(n);
      }
      return more;
    })
    .then(function () {
      var w = q('.ca-live-window', strip()).getBoundingClientRect();
      var lines = all('.ca-live-line', strip());
      var lastLine = lines[lines.length - 1].getBoundingClientRect();
      check('many lines later, the latest is at the bottom of its window and the older go up out of it', Math.abs(lastLine.bottom - w.bottom) < 2 && lines[0].getBoundingClientRect().bottom < w.top, lastLine.bottom + ' vs ' + w.bottom);
      check('and the strip is as tall as it was', Math.abs(strip().getBoundingClientRect().height - height) < 1, strip().getBoundingClientRect().height + ' vs ' + height);
      q('.ca-sessinsp-head button[aria-label="Expand to the window"]').click();
      return until(function () { return q('.ca-win-body.is-panel-max') && strip(); }, 3000, 'the panel expanded to the window');
    })
    .then(function () {
      var c = strip().getBoundingClientRect();
      var head = q('.ca-live-head', strip()).getBoundingClientRect();
      check('expanded to the window, it keeps to the box’s column, its insides as they were', offBox() < 1 && head.left - c.left < 20, offBox() + 'px off, head ' + (head.left - c.left) + 'px in');
      q('.ca-sessinsp-head button[aria-label="Show the list"]').click();
      q('.ca-live-btn[aria-label="Notes"]', strip()).click();
      return until(function () { return q('.ca-live-notes', strip()); }, 2000, 'its notes');
    })
    .then(function (notes) {
      check('Notes shows the notes it keeps', notes.textContent.indexOf('Northwind renewal') >= 0 && q('.ca-live-btn[aria-label="Notes"]', strip()).getAttribute('aria-pressed') === 'true', notes.textContent.slice(0, 80));
      // A panel (or the notch's card) too short for its header, the card with its notes open and
      // the box: it scrolls as a whole, and its foot, the box and Stop, can be scrolled to.
      var panel = q('.ca-insp.ca-sessinsp');
      panel.style.flex = 'none';
      panel.style.height = '420px';
      panel.scrollTop = panel.scrollHeight;
      var p = panel.getBoundingClientRect();
      var inside = function (el) { var r = el.getBoundingClientRect(); return r.top >= p.top - 1 && r.bottom <= p.bottom + 1; };
      check('too short for it all, it scrolls as a whole, the box and Stop in reach', getComputedStyle(panel).overflowY === 'auto' && inside(field()) && inside(q('.ca-live-btn.is-stop', strip())), getComputedStyle(panel).overflowY + ', box ' + Math.round(field().getBoundingClientRect().bottom) + ' / ' + Math.round(p.bottom));
      panel.style.flex = '';
      panel.style.height = '';
      panel.scrollTop = 0;
      q('.ca-live-btn.is-stop', strip()).click();
      return until(function () { var l = last('listen'); return l && l.on === false; }, 2000, 'the engine asked to stop');
    })
    .then(function () {
      check('Stop ends its listening', last('listen').key === key, JSON.stringify(last('listen')));
    })
    .then(done)
    .catch(stopped);
})();
