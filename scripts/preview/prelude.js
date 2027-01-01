// What every check script starts from. preview.sh loads this ahead of a check (and of a
// PREVIEW_INIT script), after fake-tauri.js, so a check only says what it proves:
//
//   until(function () { return q('.ca-thing'); }, 20000)
//     .then(function (thing) {
//       rightClick(thing);
//       check('its menu pins it', menuLabels().indexOf('Pin') >= 0, menuLabels().join(' | '));
//     })
//     .then(done)
//     .catch(stopped);
//
// done() puts the one result in the page's title, which preview.sh prints and exits by:
//
//   done: PASS 7/7
//   done: FAIL 5/7 <name>: <why>; <name>: <why>
//
// followed, when there are any, by ` ## unanswered: …`, the commands fake-tauri.js had no
// answer for (each resolved null; a new command that renders as nothing shows up here), and
// ` ## note: …`, what the check wanted said (note(): a step skipped for want of data, a menu to
// read). A check that proved nothing fails: a script that can't find what it needs throws, or
// calls stopped() itself, and says what was missing.
//
// It works on Chrome's virtual time (single-check preview.sh) and on the real clock
// (PREVIEW_WAIT or the persistent-Chrome CDP runner in runner.mjs) alike: waits go by
// timers and Date.now(), never by frames or performance.now(), which stand still on virtual time.
// The app rewrites the title as its counts change, so what a check says is put back whenever it does.
(function () {
  var title = null;
  var keep = function () {
    if (title === null || document.title === title) return;
    document.title = title;
    title = document.title;
  };
  var keepTimer = setInterval(keep, 50);
  new MutationObserver(keep).observe(document.head, { subtree: true, childList: true, characterData: true });

  // Where the check has got to, for whoever reads the title before it's done. The page gives a
  // title back with its white space run together, so that's how it's kept: one that never read
  // back the same would be put back for ever. Once it's done, stop polling (MutationObserver still
  // holds the title) so virtual-time runs don't grind through the rest of their budget, and notify
  // the CDP runner immediately when present.
  window.say = function (text) {
    title = String(text).replace(/\s+/g, ' ').trim();
    keep();
    if (title.indexOf('done:') === 0) {
      if (keepTimer) {
        clearInterval(keepTimer);
        keepTimer = 0;
      }
      if (typeof window.__codealongDone === 'function') window.__codealongDone(title);
    }
  };

  window.wait = function (ms) { return new Promise(function (r) { setTimeout(r, ms); }); };
  // Resolves with what `f` returns once that's something, or fails after `ms`, saying what it
  // waited for: `what`, or else what `f` asks.
  window.until = function (f, ms, what) {
    var start = Date.now();
    return new Promise(function (res, rej) {
      (function poll() {
        var v = f();
        if (v) return res(v);
        if (Date.now() - start > ms) {
          return rej(new Error('timeout: ' + (what || String(f).replace(/\s+/g, ' ').replace(/^function \(\) \{ return /, '').replace(/;? \}$/, '').slice(0, 120))));
        }
        setTimeout(poll, 10);
      })();
    });
  };
  // Shorthand for `until`: accepts either a CSS selector string (resolves with `q(target)`) or a
  // predicate function, defaulting to a 10s deadline.
  window.waitFor = function (target, ms, what) {
    var deadline = ms == null ? 10000 : ms;
    if (typeof target === 'string') {
      return window.until(function () { return window.q(target); }, deadline, what || target);
    }
    return window.until(target, deadline, what);
  };

  var results = [];
  var notes = [];
  // One thing the check proves. `why` is what it found, said only when it fails.
  window.check = function (name, ok, why) { results.push({ name: name, ok: !!ok, why: why }); };
  // Something to say beside the result that isn't a failure.
  window.note = function (text) { notes.push(String(text)); };
  // Chrome cuts a title at 4,096 characters, and ` ## ` is what sets the parts of a result apart.
  var short = function (text, most) {
    text = String(text).replace(/ ##+ /g, ' # ');
    return text.length > most ? text.slice(0, most - 1) + '…' : text;
  };
  window.done = function () {
    var failed = results.filter(function (r) { return !r.ok; });
    var passed = results.length - failed.length;
    if (results.length === 0) failed = [{ name: 'nothing was checked' }];
    var text = (failed.length ? 'FAIL ' : 'PASS ') + passed + '/' + results.length;
    if (failed.length) {
      text += ' ' + short(failed.map(function (r) { return r.name + (r.why == null || r.why === '' ? '' : ': ' + short(r.why, 300)); }).join('; '), 2400);
    }
    if ((window.__unknown || []).length) text += ' ## unanswered: ' + window.__unknown.join(', ');
    // preview.sh sizes the window so the page is the size asked for; a Chrome that frames its
    // windows differently would show up here.
    var asked = window.__PREVIEW_SIZE__;
    if (asked && asked !== innerWidth + ',' + innerHeight) notes.push('the page is ' + innerWidth + ' by ' + innerHeight + ', not the ' + asked.replace(',', ' by ') + ' asked for');
    if (notes.length) text += ' ## note: ' + short(notes.join('; '), 3000);
    window.say('done: ' + text.slice(0, 4000));
  };
  // The check couldn't go on: a failure of its own, then the result. For a promise chain's catch.
  window.stopped = function (e) {
    window.check('stopped', false, e && e.message ? e.message : String(e));
    window.done();
  };

  // The commands the page sent, as fake-tauri.js recorded them: [name, args, options] each.
  window.calls = function (cmd) { return window.__calls.filter(function (c) { return c[0] === cmd; }); };
  // Their arguments alone, and the latest one's (null when it was never sent).
  window.sent = function (cmd) { return window.calls(cmd).map(function (c) { return c[1]; }); };
  window.last = function (cmd) {
    var c = window.calls(cmd);
    return c.length ? c[c.length - 1][1] : null;
  };
  // What Archive asked for, their arguments: it ends a session as Mark as done does, with
  // `cleanUp` (menus/done.ts `finishSession`). Unarchive is still `archive_session`.
  window.archives = function () { return window.sent('session_done').filter(function (a) { return a && a.cleanUp; }); };

  window.q = function (sel, root) { return (root || document).querySelector(sel); };
  window.all = function (sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); };
  // A choice among a list's settings, behind the View button over the list (ListBar.tsx
  // `ViewMenu`), by its words: `viewChoice('Two lines')`, or within one setting,
  // `viewChoice('Repo', 'Group')`. The popover opens as it's asked for and stays up while choices
  // are clicked, so until() can ask again: null while it isn't up yet.
  window.viewChoice = function (words, setting) {
    var pop = q('.ca-viewmenu-pop');
    if (!pop) {
      var btn = q('.ca-viewmenu-btn');
      if (btn) btn.click();
      return null;
    }
    var groups = all('[role="radiogroup"]', pop).filter(function (g) { return !setting || g.getAttribute('aria-label') === setting; });
    var buttons = groups.reduce(function (a, g) { return a.concat(all('button', g)); }, []);
    return buttons.filter(function (b) { return b.textContent.trim() === words; })[0] || null;
  };
  // What narrows the list, under the View menu's settings (ViewFilters.tsx): its devices, Active
  // in, statuses, facets and saved views. The menu opens as it's asked for, so until() can ask
  // again: null while it isn't up yet.
  window.viewFilters = function () {
    var pop = q('.ca-viewmenu-pop');
    if (!pop) {
      var btn = q('.ca-viewmenu-btn');
      if (btn) btn.click();
      return null;
    }
    return q('.ca-viewfilters', pop);
  };
  // A setting's choices behind View, by their words: `viewChoices('Group')`.
  window.viewChoices = function (setting) {
    var g = q('.ca-viewmenu-pop [role="radiogroup"][aria-label="' + setting + '"]');
    return g ? all('button', g).map(function (b) { return b.textContent.trim(); }) : [];
  };
  // Types into a field React controls: the value goes in under React, then the event it hears.
  window.type = function (el, text) {
    var proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, text);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  window.key = function (el, init) { el.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ bubbles: true, cancelable: true }, init))); };
  // Dispatches a keydown event for `keyName` (with optional modifier flags) on `el` (or the
  // focused element / document body).
  window.press = function (el, keyName, extra) {
    var target = el || document.activeElement || document.body;
    window.key(target, Object.assign({ key: keyName }, extra || {}));
  };
  // Wraps `window.__TAURI_INTERNALS__.invoke` so check scripts override individual commands
  // cleanly without hand-rolling wrapper boilerplate. Each handler receives `(args, next, options)`
  // where `next()` calls the underlying invoke; handled calls are recorded in `window.__calls`
  // automatically (unless `next()` is returned, which records via the underlying stub). Returns
  // a `restore()` function.
  var MOCK_PASS = {};
  window.mockInvoke = function (handlers) {
    var tauri = window.__TAURI_INTERNALS__;
    var prev = tauri.invoke;
    tauri.invoke = function (cmd, args, options) {
      if (Object.prototype.hasOwnProperty.call(handlers, cmd)) {
        var calledNext = false;
        var next = function () {
          calledNext = true;
          return prev(cmd, args, options);
        };
        var handler = handlers[cmd];
        var out = typeof handler === 'function' ? handler(args, next, options) : handler;
        if (out === MOCK_PASS) return prev(cmd, args, options);
        if (!calledNext && Array.isArray(window.__calls)) window.__calls.push([cmd, args, options]);
        return Promise.resolve(out);
      }
      return prev(cmd, args, options);
    };
    return function restore() { tauri.invoke = prev; };
  };
  window.mockInvoke.PASS = MOCK_PASS;
  // Moves the pointer onto an element, as a hand does before it clicks: the quick panel does a
  // row only when the pointer was moved onto it (src/aim.ts), so a bare click() there only
  // selects. Each call is a move to somewhere new on the screen, which it returns as {x, y}.
  var pointer = 0;
  window.pointAt = function (el) {
    var r = el.getBoundingClientRect();
    var x = Math.round(r.left + r.width / 2) + (++pointer % 2);
    var y = Math.round(r.top + r.height / 2);
    el.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, cancelable: true, clientX: x, clientY: y, screenX: x, screenY: y }));
    return { x: x, y: y };
  };
  // What a drag across everything in `el` would select, and ⌘C copy: Chrome's selection leaves
  // out what can't be selected, as most of a window can't (base.css). It's let go after.
  window.selectedIn = function (el) {
    var range = document.createRange();
    range.selectNodeContents(el);
    var selection = getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    var text = selection.toString();
    selection.removeAllRanges();
    return text;
  };

  // Native menus aren't drawn, but the page makes and "shows" them: a right-click runs to the
  // end, and the menu it asked for is the last one made.
  window.rightClick = function (el, init) { el.dispatchEvent(new MouseEvent('contextmenu', Object.assign({ bubbles: true, cancelable: true }, init))); };
  // How many menus the page has made, to tell that a click made one.
  window.menus = function () { return window.calls('plugin:menu|new').length; };
  // The last menu as the page made it: items with `text`, `id`, `handler`, `items`…
  window.lastMenu = function () {
    var m = window.calls('plugin:menu|new');
    return m.length ? m[m.length - 1][1].options.items : [];
  };
  // Picks one of those items, as choosing it would.
  window.pick = function (item) { window['_' + item.handler.id]({ index: 0, message: item.id }); };
  // The last menu's labels as fake-tauri.js's __menu lists them ("Parent › Item", " ✓" when
  // checked), and one label's pick().
  window.menuLabels = function () { return window.__menu().map(function (x) { return x[0]; }); };
  window.menuItem = function (label) { return (window.__menu().filter(function (x) { return x[0] === label; })[0] || [])[1]; };
  // What can be done from the head of a panel (PanelHead.tsx) or the strip over a card
  // (SessionPanel.tsx `QueueStrip`), in order, but for ⋯ and a split's chevron; and one's words,
  // an icon's too, which only a screen reader is given, without its key, a count or a hint.
  window.actionsIn = function (over) { return window.all('.ca-hotkeys .ca-hotkey:not(.is-more):not(.is-split-more)', over); };
  window.actionWords = function (button) {
    var words = window.q(':scope > span', button);
    return words && words.firstChild ? words.firstChild.textContent.split(' · ')[0].trim() : '';
  };
  window.actionIn = function (over, words) { return window.actionsIn(over).filter(function (b) { return window.actionWords(b) === words; })[0]; };
  // How many Next in the head says wait after what's shown, as it's drawn; '' where it says none.
  window.nextSays = function () { return (window.q('.ca-panelhead .is-next b') || {}).textContent || ''; };
  // What's uneven in the row of buttons a head has (PanelHead.tsx), by what's drawn of each and not
  // by its box, which an icon like ‹ fills only a third of; or null. Each is as far from the next as
  // any two are, each key as far from its icon, Snooze's ⌄ close to what it's of, and the words
  // stand level with the icons by the middle of their capitals. One with a fill of its own (Wake
  // now) is left out, and what it parts isn't measured across it: where that leaves no two side by
  // side (a narrow head with one, whose other icons ⋯ has), nothing is uneven.
  window.uneven = function (head) {
    var shows = function (el) { return el.getClientRects().length > 0; };
    var ends = function (rects) { return { left: Math.min.apply(null, rects.map(function (r) { return r.left; })), right: Math.max.apply(null, rects.map(function (r) { return r.right; })) }; };
    var icon = function (svg) {
      var half = (parseFloat(getComputedStyle(svg).strokeWidth) * svg.getBoundingClientRect().width) / 48;
      var e = ends(window.all('*', svg).map(function (s) { return s.getBoundingClientRect(); }));
      return { left: e.left - half, right: e.right + half };
    };
    var pen = document.createElement('canvas').getContext('2d');
    var inked = function (el, text) {
      pen.font = getComputedStyle(el).font;
      return pen.measureText(text);
    };
    // From the first letter's left edge to the last one's right: a line's box has room past both.
    var words = function (el) {
      var r = document.createRange();
      r.selectNodeContents(el);
      var box = r.getBoundingClientRect(), last = window.q('b', el) || el;
      var end = inked(last, last.textContent);
      return { left: box.left - inked(el, el.textContent).actualBoundingBoxLeft, right: box.right - (end.width - end.actualBoundingBoxRight) };
    };
    var middle = function (el) {
      var mark = document.createElement('span');
      mark.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline';
      el.insertBefore(mark, el.firstChild);
      var y = mark.getBoundingClientRect().bottom;
      mark.remove();
      return y - inked(el, 'H').actualBoundingBoxAscent / 2;
    };
    var between = [], keys = [], wrong = null, before = null;
    window.all('.ca-hotkeys .ca-hotkey', head).filter(shows).forEach(function (b) {
      if (b.matches('.is-pill')) return void (before = null);
      var name = (b.getAttribute('aria-label') || window.actionWords(b)).split('.')[0];
      var svg = window.q('.ca-icon', b);
      var said = window.all('kbd, span:not(.ca-sr)', b).filter(shows);
      var parts = (svg ? [icon(svg)] : []).concat(said.map(words));
      var level = b.getBoundingClientRect().top + b.getBoundingClientRect().height / 2;
      said.forEach(function (el) {
        var off = middle(el) - level;
        if (Math.abs(off) > 0.6) wrong = wrong || el.textContent + ' is ' + off.toFixed(1) + 'px off the middle of the icons';
      });
      if (svg && said.length) keys.push({ of: name, gap: parts[1].left - parts[0].right });
      if (b.matches('.is-split-more')) {
        if (parts[0].left - before.right > 8) wrong = wrong || '⌄ is ' + (parts[0].left - before.right).toFixed(1) + 'px from what it’s of';
      } else if (before) between.push({ of: before.name + ' to ' + name, gap: parts[0].left - before.right });
      before = { name: name, right: ends(parts).right };
    });
    [between, keys].forEach(function (gaps) {
      if (gaps.length < 2) return;
      gaps.sort(function (a, b) { return a.gap - b.gap; });
      var least = gaps[0], most = gaps[gaps.length - 1];
      if (most.gap - least.gap > 3) wrong = wrong || most.of + ' is ' + most.gap.toFixed(1) + 'px, ' + least.of + ' ' + least.gap.toFixed(1) + 'px';
    });
    return wrong;
  };
  // The first two of some elements drawn over one another, in words, or null: buttons on a line that
  // hasn't room for them all.
  window.overlap = function (els) {
    var shown = els.filter(function (el) { return el.getClientRects().length > 0; });
    var name = function (el) { return el.getAttribute('aria-label') || el.textContent.trim() || el.className; };
    for (var i = 0; i < shown.length; i++) {
      for (var j = i + 1; j < shown.length; j++) {
        var a = shown[i].getBoundingClientRect();
        var b = shown[j].getBoundingClientRect();
        if (a.right > b.left + 0.5 && b.right > a.left + 0.5 && a.bottom > b.top + 0.5 && b.bottom > a.top + 0.5) return name(shown[i]) + ' over ' + name(shown[j]);
      }
    }
    return null;
  };
  // Right-clicks and waits for the menu that asks for: resolves with its labels.
  window.menuOf = function (el, init) {
    var before = window.menus();
    window.rightClick(el, init);
    return window.until(function () { return window.menus() > before; }, 3000, 'no menu').then(window.menuLabels);
  };

  // The quick panel's box, which is the new session's (Quick.tsx, QuickStart.tsx): its Start, what
  // its tooltip says it does, the line under the box, the project its list keeps to, and where a
  // session would run, as the agent chip's tooltip says it.
  // New session (NewSession.tsx), whose box is the quick panel's: where it starts, by its worktree's
  // folder, and whom it starts, and the way out of it.
  window.newSession = {
    panel: function () { return q('.ca-newsess'); },
    chip: function (key) { return all('.ca-newsess .ca-composer-footrow [data-picker-trigger]').filter(function (c) { return c.title.indexOf(key) >= 0; })[0]; },
    startsIn: function (path) { var c = window.newSession.chip('Worktree (⌘B)'); return !!c && c.title.split('\n')[1] === path.replace(/^\/Users\/[^/]+/, '~'); },
    agent: function () { var c = window.newSession.chip('(⌘L)'); return c ? q('span', c).textContent : ''; },
    close: function () { q('.ca-newsess [aria-label="Close"]').click(); },
  };
  window.quickBox = {
    start: function () { return q('.ca-quick-start'); },
    lit: function () { return !!q('.ca-quick-go.is-active'); },
    ready: function () { return !!q('.ca-quick-go:not(.is-disabled)'); },
    does: function () { var b = q('.ca-quick-start'); return b ? b.title : ''; },
    said: function () { var p = q('.ca-quick-said'); return p ? p.textContent : ''; },
    project: function () {
      var at = q('.ca-quick-scope .ca-quick-project');
      return at ? at.textContent : '';
    },
    // Its chip for where a session starts: the repo, and the worktree in it, `main` where it says none.
    at: function () { return all('.ca-quick-chip').filter(function (b) { return /(^|\n)Repo \(/.test(b.title); })[0]; },
    repo: function () { var c = window.quickBox.at(); return c ? q('span', c).textContent.split(' / ')[0] : null; },
    tree: function () { var c = window.quickBox.at(); return c && /Worktree \(/.test(c.title) ? q('span', c).textContent.split(' / ')[1] || 'main' : null; },
    // A repo's own line in its menu, which says the worktree after it where a session starts in it.
    line: function (repo) { return all('.ca-picker-opt:not(.is-under)').filter(function (o) { return q('.ca-picker-title', o).textContent.split(' / ')[0] === repo; })[0]; },
    place: function () { var c = q('.ca-quick-agent .ca-quick-chip'); var m = c && /, in (.+)\n/.exec(c.title); return m ? m[1] : ''; },
  };
})();
