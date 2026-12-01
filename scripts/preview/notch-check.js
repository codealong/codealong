// Checks the bar docked in the notch (Notch.tsx): closed it counts all that waits on you, as the
// most urgent kind, which open shows kind by kind, and tells Codealong its shape; pointing at it
// grows it a little at once and opens it after a moment, the clip only ever growing and the
// window never resized; open, it keeps one width, a note folding pills and what still overflows
// wrapping onto another line rather than widening it; leaving closes it after a moment; a click
// opens it at once, on the current session; a peek up elsewhere (a card's on the desktop) doesn't hold it open, since a docked bar
// has none of its own; and Codealong's own word of the pointer (`notch-pointer`) works as the
// page's events do. The session it shows under its pills has notch-session-check.js.
// @fixture-run: PREVIEW_WAIT=40000 scripts/preview.sh notch '' scripts/preview/notch-check.js
(function () {
  var notch = function () { return document.querySelector('.ca-notch'); };
  var shape = function () { return document.querySelector('.ca-notch-shape'); };
  var isOpen = function () { return notch() && notch().classList.contains('is-open'); };
  var calls = sent;
  var fits = function () { return calls('fit_bar').map(function (a) { return a.width + 'x' + a.height; }); };
  var lastShape = function () { var s = calls('notch_shape'); return s[s.length - 1]; };
  // The clip's left inset as drawn now, from its computed value: inset(0px 123px 34px round …),
  // which gives one to four lengths, top first, the left one last.
  var inset = function () {
    var m = /inset\(([^)]*?)(?: round|\))/.exec(getComputedStyle(shape()).clipPath);
    if (!m) return NaN;
    var v = m[1].trim().split(/\s+/).map(parseFloat);
    return v.length === 4 ? v[3] : v.length >= 2 ? v[1] : v[0];
  };
  var enter = function () { shape().dispatchEvent(new PointerEvent('pointerover', { bubbles: true })); };
  var leave = function () { shape().dispatchEvent(new PointerEvent('pointerout', { bubbles: true, relatedTarget: document.body })); };
  var closedW = 185 + 2 * 44;
  // Each count beside the camera: its kind and its number.
  var counts = function () {
    return all('.ca-notch-count').map(function (c) { return { kind: /is-(needs|reviews|merges|due|unread|working)/.exec(c.className)[1], n: Number(c.textContent) }; });
  };
  var shut;

  say('notch check: waiting for it');
  var windowAtStart;
  var fitsAtStart = 0;
  until(function () { return notch() && calls('notch_shape').length > 0 && document.querySelector('.ca-notch-count'); }, 15000)
    .then(function () { return wait(400); })
    .then(function () {
      windowAtStart = fits()[fits().length - 1];
      fitsAtStart = fits().length;
      var s = lastShape();
      check('says its closed shape', s.w === closedW && s.h === 32 && s.y === 0, JSON.stringify(s));
      check('shows a count', !!document.querySelector('.ca-notch-side.is-right .ca-notch-count'));
      shut = counts()[0];
      check('dark', document.documentElement.dataset.theme === 'dark');
      enter();
      return wait(100);
    })
    .then(function () {
      check('not open at once', !isOpen());
      check('grows a little under the pointer', lastShape().w === closedW + 8, JSON.stringify(lastShape()));
      // Sample the clip as it opens: it only ever narrows its inset, the window stays put, and the
      // left corner reaches the same 3 points under the shape's edge every frame: it moves in step
      // with the shape, and no seam shows between them.
      var samples = [];
      var overlaps = [];
      var sampler = setInterval(function () {
        var i = inset();
        samples.push(i);
        var ear = document.querySelector('.ca-notch-ear.is-left').getBoundingClientRect().right;
        overlaps.push(ear - (notch().getBoundingClientRect().left + i));
      }, 16);
      return until(isOpen, 1500)
        .then(function () { return wait(600); })
        .then(function () {
          clearInterval(sampler);
          var back = samples.filter(function (v, i) { return i > 0 && v > samples[i - 1] + 0.5; }).length;
          // It's laid out as wide as it gets with a session; the pills show through the clip.
          var rest = (notch().getBoundingClientRect().width - lastShape().w) / 2;
          check('opens smoothly, never jumping back', back === 0 && samples[samples.length - 1] === rest, back + ' backward steps in ' + samples.length + ', last ' + samples[samples.length - 1] + ' of ' + rest);
          check('never resizes its window', fits().slice(fitsAtStart).every(function (f) { return f === windowAtStart; }), windowAtStart + ' then ' + fits().slice(fitsAtStart).join(' '));
          var least = Math.min.apply(null, overlaps);
          var most = Math.max.apply(null, overlaps);
          check('the corner reaches under the shape, in step with it throughout', least >= 2.5 && most - least < 0.5, 'overlap ' + least.toFixed(2) + ' to ' + most.toFixed(2));
          check('the shadow shows open', getComputedStyle(document.querySelector('.ca-notch-shadow')).opacity === '1');
          check('says its open shape', lastShape().w > closedW && lastShape().h > 32, JSON.stringify(lastShape()));
          check('pills below', notch().querySelectorAll('.ca-notch-body .ca-hud-pill').length > 0);
          // Closed, the count was all of what each kind open counts that waits on you, or what's
          // working with nothing waiting, as the first kind open.
          var open = counts();
          var waits = open.filter(function (c) { return c.kind !== 'working'; }).reduce(function (sum, c) { return sum + c.n; }, 0);
          check('closed it counted all that waits, as its most urgent kind', shut.kind === open[0].kind && shut.n === (waits || open[0].n), JSON.stringify(shut) + ' closed, ' + JSON.stringify(open) + ' open');
        });
    })
    .then(function () {
      // Open, it's one width whatever the pills are: a note on the bar (how a review went, say)
      // folds pills to make room rather than widening it, and the pills fit inside it.
      var openW = lastShape().w;
      var shown = function () {
        var left = notch().getBoundingClientRect().left + inset();
        var body = document.querySelector('.ca-notch-body').getBoundingClientRect();
        return { fits: body.left >= left - 0.5 && body.right <= left + openW + 0.5, says: Math.round(body.left) + ' to ' + Math.round(body.right) + ' in ' + Math.round(left) + ' to ' + Math.round(left + openW) };
      };
      var before = shown();
      check('its pills fit inside it', before.fits, before.says);
      var note = function () { return document.querySelector('.ca-notch-body .ca-hud-pill.is-info'); };
      window.__emit('bar-note', { key: 'not-on-the-bar', message: 'Approved #1477, and a good deal more said about how it went.', tone: 'info' });
      return until(note, 2000, 'the note on the bar')
        .then(function () { return wait(300); })
        .then(function () {
          check('a note on the bar leaves its width as it was', lastShape().w === openW, openW + ' then ' + JSON.stringify(lastShape()));
          var after = shown();
          check('the pills fit inside it with the note among them', after.fits, after.says);
          note().click();
          return until(function () { return !note(); }, 2000, 'the note gone');
        })
        .then(function () { return wait(300); })
        .then(function () {
          check('and it keeps that width as the note goes', lastShape().w === openW, JSON.stringify(lastShape()));
        });
    })
    .then(function () {
      // More than fits with every group folded (five sessions hearing, whose pills never fold):
      // they go onto another line, the shape taller and no wider, none of them cut off.
      var openW = lastShape().w;
      var feed;
      return fetch('./bar-feed.json')
        .then(function (r) { return r.json(); })
        .then(function (f) {
          feed = Object.assign({}, f, { loading: false });
          var hearing = [1, 2, 3, 4, 5].map(function (i) {
            return { key: 'hearing-' + i, laneId: 'hearing-lane-' + i, title: 'A long call about the renewal, number ' + i, id: String(i), startedAt: Date.now() - 60e3, role: 'coach', mic: true, playback: true, transcript: '', notes: '', cueAt: 0 };
          });
          window.__emit('bar-feed', Object.assign({}, feed, { listenings: hearing }));
          return until(function () { return all('.ca-notch-body .ca-hud-pill.is-hearing').length === 5; }, 3000, 'the sessions hearing');
        })
        .then(function () { return wait(400); })
        .then(function () {
          var s = lastShape();
          var box = notch().getBoundingClientRect();
          var left = box.left + inset();
          var out = all('.ca-notch-body .ca-hud-pill').filter(function (p) {
            var r = p.getBoundingClientRect();
            return r.left < left - 0.5 || r.right > left + s.w + 0.5 || r.bottom > box.top + s.h + 0.5;
          });
          check('pills that don’t fit go onto another line, no wider', s.w === openW && all('.ca-notch-body .ca-hud-pill.is-hearing').length === 5, openW + ' then ' + JSON.stringify(s));
          check('none of them cut off', out.length === 0, out.length + ' outside: ' + out.map(function (p) { return p.textContent; }).join(', '));
          window.__emit('bar-feed', feed);
          return until(function () { return all('.ca-notch-body .ca-hud-pill.is-hearing').length === 0; }, 3000, 'the sessions hearing gone');
        })
        .then(function () { return wait(400); })
        .then(function () {
          check('and it keeps its width as they go', lastShape().w === openW, JSON.stringify(lastShape()));
        });
    })
    .then(function () {
      leave();
      return wait(250);
    })
    .then(function () {
      check('stays a moment after leaving', isOpen());
      return until(function () { return !isOpen(); }, 1500);
    })
    .then(function () {
      check('closes, saying its closed shape', lastShape().w === closedW, JSON.stringify(lastShape()));
      shape().click();
      return wait(100);
    })
    .then(function () {
      check('a click opens it at once', isOpen());
      // On the current session, when the bar has any (notch-session-check.js has the rest).
      check('on a session when there is one', !document.querySelector('.ca-notch-body .ca-hud-pill[data-key]') || notch().classList.contains('is-session'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
      return until(function () { return !isOpen(); }, 2000).then(function () { check('Escape closes it', true); });
    })
    .then(function () { return wait(500); })
    .then(function () {
      enter();
      return until(isOpen, 1500);
    })
    .then(function () {
      window.__emit('peek', { key: 'some-session', engaged: false });
      leave();
      return until(function () { return !isOpen(); }, 2000).then(function () { check('closes with a peek up elsewhere', true); });
    })
    .then(function () {
      window.__emit('peek', { key: null, engaged: false });
      return wait(100);
    })
    .then(function () {
      // Codealong's word of the pointer, as in the app, where the window lets it through.
      window.__emit('notch-pointer', true);
      return until(isOpen, 1500).then(function () { check('opens on Codealong’s word', true); });
    })
    .then(function () {
      window.__emit('notch-pointer', false);
      return until(function () { return !isOpen(); }, 1500).then(function () { check('closes on it', true); });
    })
    .then(done)
    .catch(stopped);
})();
