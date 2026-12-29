// Checks the bar docked in the notch (Notch.tsx) and its line (QueueLine.tsx): closed it has the
// first few that wait on the camera's left and counts them all on its right, which open the line
// counts kind by kind, and tells Codealong its shape; pointing at it
// grows it a little at once and opens it after a moment, the clip only ever growing and the
// window never resized; open, the line fits inside it, counting what there's no room for, what's at
// work turns only then, and the one under the pointer is named; it keeps one width, a note or sessions hearing going onto
// lines of their own rather than widening it; leaving closes it after a moment; a click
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
  // With more than one thing waiting, or any at work, closed it has room for the line.
  var closedW = 185 + 2 * 74;
  // What it says there are of each kind open, under the line, and how many the line draws or counts.
  var counts = function () {
    var drawn = all('.ca-notch-body .ca-line-kind, .ca-notch-body .ca-line-rings').map(function (k) { return all('.ca-line-bead', k).reduce(function (sum, b) { return sum + (b.classList.contains('is-more') ? Number(b.textContent.replace('+', '')) : 1); }, 0); });
    return all('.ca-notch-names .ca-line-count').map(function (c, i) { return { kind: /is-(needs|error|reviews|merges|due|unread|working)/.exec(c.className)[1], n: Number(c.querySelector('b').textContent), drawn: drawn[i] }; });
  };
  // The sessions at work whose ring turns.
  var turning = function () { return all('.ca-notch-body .ca-line-rings [data-key]').filter(function (b) { return b.getAnimations({ subtree: true }).some(function (a) { return a.animationName === 'ca-sweep' && a.playState === 'running'; }); }); };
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
      check('draws nothing under it closed, where its window would hold Touch ID back', s.under === 0 && s.side === 6, JSON.stringify(s));
      var count = document.querySelector('.ca-notch-side.is-right .ca-notch-count');
      check('shows a count', !!count);
      shut = { kind: /is-(needs|error|reviews|merges|due|unread|working)/.exec(count.className)[1], n: Number(count.textContent) };
      // The front of the line and the lights are inside the closed shape, clear of the camera.
      var ahead = all('.ca-notch-side.is-left .ca-line-ahead .ca-line-bead').map(function (b) { return b.getBoundingClientRect(); });
      var cam = document.querySelector('.ca-notch-cam').getBoundingClientRect();
      check('has the first three that wait beside the camera, inside its shape', ahead.length === 3 && ahead.every(function (r) { return r.left >= s.x && r.right <= cam.left && r.top >= 0 && r.bottom <= s.h; }), JSON.stringify(ahead.map(function (r) { return [Math.round(r.left), Math.round(r.right)]; })) + ' in ' + s.x + ' to ' + cam.left);
      var lights = all('.ca-notch-side.is-right .ca-line-dot').map(function (d) { return d.getBoundingClientRect(); });
      check('and lights for what works after the count, inside it too', lights.length > 0 && lights.every(function (r) { return r.left > count.getBoundingClientRect().right && r.right <= s.x + s.w; }), lights.length + ' lights');
      check('the mark gives its place to the line', getComputedStyle(document.querySelector('.ca-notch-side.is-left .ca-hud-mark')).opacity === '0');
      check('dark', document.documentElement.dataset.theme === 'dark');
      check('nothing turns out of sight', turning().length === 0, turning().length + ' turning');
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
          check('and the room its shadow takes', lastShape().side === 20 && lastShape().under === 32, JSON.stringify(lastShape()));
          check('the line below', all('.ca-notch-body .ca-line-bead').length > 0);
          check('and the mark back beside the camera', getComputedStyle(document.querySelector('.ca-notch-side.is-left .ca-hud-mark')).opacity === '1' && getComputedStyle(document.querySelector('.ca-notch-shut')).opacity === '0');
          // Closed, the count was all of what each kind open counts that waits on you, or what's
          // working with nothing waiting, as the first kind open.
          var open = counts();
          var waits = open.filter(function (c) { return c.kind !== 'working'; }).reduce(function (sum, c) { return sum + c.n; }, 0);
          check('closed it counted all that waits, colored as the first', shut.kind === /is-(needs|error|reviews|merges|due|unread)/.exec(document.querySelector('.ca-notch-body .ca-line-bead').className)[1] && shut.n === waits, JSON.stringify(shut) + ' closed, ' + JSON.stringify(open) + ' open');
          check('each kind counts what it draws and what it hasn’t room for, what’s at work too', open.length > 1 && open.every(function (c) { return c.n === c.drawn; }), JSON.stringify(open));
        });
    })
    .then(function () {
      // With little waiting there's room for a ring for each at work, which turns but for one that
      // only waits on a command it left running, those last.
      return fetch('./bar-feed.json').then(function (r) { return r.json(); }).then(function (feed) {
        var working = feed.items.filter(function (i) { return i.group === 'working'; });
        var held = working.filter(function (i) { return i.waiting; }).length;
        var rings = function () { return all('.ca-notch-body .ca-line-rings [data-key]'); };
        window.__emit('bar-feed', Object.assign({}, feed, { loading: false, items: feed.items.filter(function (i) { return i.group !== 'working'; }).slice(0, 2).concat(working), reviews: [], due: [] }));
        return until(function () { return rings().length === working.length; }, 3000, 'a ring for each at work').then(function () {
          var runs = working.length - held;
          var turns = turning();
          check('what’s at work turns, but one that only waits on a command it left running', held > 0 && runs > 0 && turns.length === runs, turns.length + ' turning of ' + runs + ' at work and ' + held + ' waiting');
          check('those last', rings().every(function (b, i) { return b.classList.contains('is-waiting') === i >= runs; }));
          window.__emit('bar-feed', Object.assign({}, feed, { loading: false }));
          return until(function () { return rings().length < working.length && all('.ca-notch-body .ca-line-kind').length > 4; }, 3000, 'the line as it was');
        });
      });
    })
    .then(function () {
      // Pointed at, one is named under the line in place of the counts, inside it: the first, and
      // the last on it, whose name runs back from its end.
      var line = document.querySelector('.ca-notch-body .ca-line');
      var openW = lastShape().w;
      // What runs past the end of it.
      var past = function (sel) { return all(sel).filter(function (el) { return el.getBoundingClientRect().right > line.getBoundingClientRect().right + 0.5; }); };
      var beads = all('.ca-notch-body .ca-line [data-key]');
      // The pointer going from one element to another, as React hears it: from the one it leaves.
      var body = document.querySelector('.ca-notch-body');
      var goes = function (from, to) { from.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, relatedTarget: to })); };
      var named = function (el) {
        goes(body, el);
        var gone = function (w) { return getComputedStyle(w).opacity === '0'; };
        return until(function () { return document.querySelector('.ca-line-named') && all('.ca-notch-names .ca-line-counts').every(gone); }, 3000, 'the name of the one pointed at, in place of the counts')
          .then(function () {
            var name = document.querySelector('.ca-line-named');
            var r = name.getBoundingClientRect();
            var l = line.getBoundingClientRect();
            var title = name.querySelector('b').textContent;
            check('the one pointed at is named under the line, in place of the counts', title.length > 0 && el.getAttribute('aria-label').indexOf(title) === 0, title);
            var words = name.querySelector('b');
            check('its own name has at least half the room, or all it needs', words.scrollWidth <= words.clientWidth + 1 || r.width <= 2 * words.getBoundingClientRect().width + 37, words.clientWidth + ' of ' + Math.round(r.width));
            check('all of its name inside it', words.getBoundingClientRect().left >= l.left - 0.5 && name.querySelector('.ca-line-where').getBoundingClientRect().right <= l.right + 0.5, Math.round(r.left) + ' to ' + Math.round(r.right) + ' in ' + Math.round(l.left) + ' to ' + Math.round(l.right));
            goes(el, body);
            return until(function () { return !document.querySelector('.ca-line-named'); }, 2000, 'its name to go');
          });
      };
      // The one under the pointer is drawn larger, which mustn't fold another off a full line.
      var drawn = function () { return all('.ca-notch-body .ca-line-bead').map(function (b) { return b.dataset.key || b.textContent; }).join(' '); };
      var was = drawn();
      beads[0].style.transform = 'scale(3)';
      return named(beads[0])
        .then(function () {
          check('and the line keeps what it had, however large that one is drawn', drawn() === was, was + ' then ' + drawn());
          beads[0].style.transform = '';
          return named(beads[beads.length - 1]);
        })
        .then(function () {
          // Halfway along, on either side of the middle, there's least room for a name: a long one
          // is cut short at its end, never run off the notch.
          var long = 'A session with a name far longer than there is room for beside where it is on the line, in whichever direction it goes';
          return fetch('./bar-feed.json').then(function (r) { return r.json(); }).then(function (feed) {
            var far = 'a-worktree-named-for-everything-the-branch-was-ever-going-to-do-and-then-some';
            var items = feed.items.map(function (i) { return Object.assign({}, i, { title: long, callsign: far }); });
            var says = function (words) { return function () { return document.querySelector('.ca-notch-body .ca-line [data-key="' + feed.items[0].key + '"]').getAttribute('aria-label').indexOf(words) === 0; }; };
            window.__emit('bar-feed', Object.assign({}, feed, { loading: false, items: items, reviews: feed.reviews.map(function (r) { return Object.assign({}, r, { title: long, repo: far }); }) }));
            return until(says(long), 3000, 'the long names').then(function () {
              var middle = line.getBoundingClientRect().left + line.getBoundingClientRect().width / 2;
              var near = all('.ca-notch-body .ca-line [data-key]').sort(function (a, b) { return Math.abs(a.getBoundingClientRect().left - middle) - Math.abs(b.getBoundingClientRect().left - middle); });
              return named(near[0]).then(function () { return named(near[1]); }).then(function () { return named(near[2]); });
            }).then(function () {
              // Zoomed out, with one project and nothing counted beside the camera, the notch is as
              // narrow as it gets, and a bit of everything on the line still doesn't run past its end.
              var was = all('.ca-notch-body .ca-line-bead').length;
              window.__emit('bar-feed', Object.assign({}, feed, { loading: false, zoom: 50, projects: feed.projects.slice(0, 1), snoozed: [], recent: [], todos: [], reviews: feed.reviews.map(function (r, n) { return Object.assign({}, r, { first: n === 0 }); }) }));
              return until(function () { return says(feed.items[0].title)() && lastShape().w < openW && all('.ca-notch-body .ca-line-bead').length < was; }, 3000, 'the line zoomed out')
                // It folds again once the page has measured it at its new width, however long that is.
                .then(function () { return until(function () { return !notch().classList.contains('is-zooming') && past('.ca-notch-body .ca-line-bead').length === 0; }, 5000, 'the line folded to fit it'); });
            }).then(function () {
              var end = line.getBoundingClientRect().right;
              var over = past('.ca-notch-names .ca-line-count');
              check('zoomed out, all of what it counts is in sight, on as many rows as that takes', over.length === 0, over.map(function (c) { return c.textContent; }).join(', ') + ' past ' + Math.round(end));
              check('with a bit of everything on the line', all('.ca-notch-body .ca-line-kind, .ca-notch-body .ca-line-rings').length > 5);
              window.__emit('bar-feed', Object.assign({}, feed, { loading: false }));
              // And the shape back at its size, which it eases to.
              return until(function () { return lastShape().w === openW && Math.abs(inset() - (notch().getBoundingClientRect().width - lastShape().w) / 2) < 0.5; }, 5000, 'the line as it was');
            });
          });
        });
    })
    .then(function () {
      // Open, it's one width whatever shows: a note on the bar (how a review went, say)
      // goes under the line rather than widening it.
      var openW = lastShape().w;
      var shown = function () {
        var left = notch().getBoundingClientRect().left + inset();
        var body = document.querySelector('.ca-notch-body').getBoundingClientRect();
        return { fits: body.left >= left - 0.5 && body.right <= left + openW + 0.5, says: Math.round(body.left) + ' to ' + Math.round(body.right) + ' in ' + Math.round(left) + ' to ' + Math.round(left + openW) };
      };
      var before = shown();
      check('its line has the width it has', before.fits, before.says);
      // Nothing on the line runs past the end of it, nor the counts under it.
      var end = document.querySelector('.ca-notch-body .ca-line').getBoundingClientRect().right;
      var past = all('.ca-notch-body .ca-line-bead').filter(function (el) { return el.getBoundingClientRect().right > end + 0.5; });
      check('and all of the line fits in it', past.length === 0, past.map(function (el) { return el.textContent; }).join(', '));
      var said = all('.ca-notch-names .ca-line-count').map(function (w) { return w.getBoundingClientRect(); });
      check('and all of what it counts', said.length > 1 && said.every(function (r) { return r.right <= end + 0.5; }), JSON.stringify(said.map(function (r) { return [Math.round(r.left), Math.round(r.right)]; })));
      var note = function () { return document.querySelector('.ca-notch-body .ca-hud-pill.is-info'); };
      window.__emit('bar-note', { key: 'not-on-the-bar', message: 'Approved #1477, and a good deal more said about how it went.', tone: 'info' });
      return until(note, 2000, 'the note on the bar')
        .then(function () { return wait(300); })
        .then(function () {
          check('a note on the bar leaves its width as it was', lastShape().w === openW, openW + ' then ' + JSON.stringify(lastShape()));
          var after = shown();
          check('and what’s in it still fits with the note among it', after.fits, after.says);
          note().click();
          return until(function () { return !note(); }, 2000, 'the note gone');
        })
        .then(function () { return wait(300); })
        .then(function () {
          check('and it keeps that width as the note goes', lastShape().w === openW, JSON.stringify(lastShape()));
        });
    })
    .then(function () {
      // Sessions hearing have pills of their own, which never fold: they go onto lines over the line, the shape taller and no wider, none of them cut off.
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
          var out = all('.ca-notch-body .ca-hud-pill, .ca-notch-body .ca-line-bead').filter(function (p) {
            var r = p.getBoundingClientRect();
            return r.left < left - 0.5 || r.right > left + s.w + 0.5 || r.bottom > box.top + s.h + 0.5;
          });
          check('the pills of sessions hearing go onto lines of their own, no wider', s.w === openW && all('.ca-notch-body .ca-hud-pill.is-hearing').length === 5, openW + ' then ' + JSON.stringify(s));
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
      check('on a session when there is one', !document.querySelector('.ca-notch-body .ca-line [data-key]') || notch().classList.contains('is-session'));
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
