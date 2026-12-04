// Checks a session popped out of the main window's panel into a window of its own (kept.rs
// `pop_session`; SessionHeader.tsx's Pop out, kept.ts). In the main window: the header's Pop out
// asks the engine for its window, with the keyboard; once the engine says it's out, the panel
// stays as it was — keeping its conversation, box and open terminal drawer tab — while its header
// button stays visible, marks itself active and switches to Show its window (clicking it brings
// the window forward, as Show its window in its menu does); a session that runs in Codealong's
// terminal keeps the Conversation / Terminal switch while popped out; once the window closes, the
// button returns to Pop out and the menu offers Open in its own window again. In the kept window:
// its Main window button, its menu, and Show in main window (for a session Codealong runs) bring
// the main window forward on the session via `show_main` (without `open_from_bar` marking it seen)
// while leaving the kept window open.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/session-window-check.js
// @fixture-run: scripts/preview.sh kept '' scripts/preview/session-window-check.js
(function () {
  // Marks a session Codealong runs once a check asks (`window.__hostedKey`), as the board would.
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd) {
    var got = real.apply(this, arguments);
    if (cmd !== 'get_board') return got;
    return got.then(function (b) {
      b.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (s.key === window.__hostedKey) Object.assign(s, { hosted: true, openTarget: 's|' + s.key + '|hosted' }); }); });
      return b;
    });
  };
  (async function () {
    try {
      if (window.__CODEALONG_KEPT__) await inKept();
      else await inMain();
      done();
    } catch (e) {
      stopped(e);
    }
  })();

  async function inMain() {
    var panel = await until(function () { return q('.ca-sessinsp[data-shows-session]'); }, 30000, 'a session in the panel');
    var key = panel.getAttribute('data-shows-session');
    await until(function () { return q('.ca-sessinsp-popout', panel); }, 5000, 'Pop out in its header');
    check('its conversation shows, with Pop out in its header', !!q('.ca-thread', panel) && !q('.ca-sessinsp-away', panel) && !q('.ca-sessinsp-popout.is-on', panel));

    // Open a terminal drawer tab before popping out so we verify the same tab stays open afterward.
    var beside = await window.__TAURI_INTERNALS__.invoke('terminal_open', { key: key, folder: '/Users/me/projects/northwind-app', command: null });
    window.__terminals[key] = window.__terminals[key].map(function (t) { return t.id === beside.id ? Object.assign({}, t, { title: 'drawer-tab' }) : t; });
    await window.__pushSides();
    var tabBefore = await until(function () { return q('.ca-termdrawer.is-open .ca-termtab.is-active .ca-termtab-label', panel); }, 5000, 'an open drawer tab before popping out');
    var tabLabel = tabBefore.textContent;

    q('.ca-sessinsp-popout', panel).click();
    await until(function () { return calls('session_window').length; }, 3000, 'a window asked for');
    var asked = last('session_window');
    check('Pop out asks for a window of its own, with the keyboard', asked.key === key && asked.keys === true, JSON.stringify(asked));
    var popBtn = await until(function () { return q('.ca-sessinsp-popout.is-on', panel); }, 3000, 'Pop out marked active once its window is open');
    var tabAfter = q('.ca-termdrawer.is-open .ca-termtab.is-active .ca-termtab-label', panel);
    check('once it’s out, the main pane stays as-is with its conversation, box and open drawer tab', !!q('.ca-thread', panel) && !!q('.ca-composer-field textarea', panel) && !!tabAfter && tabAfter.textContent === tabLabel && !q('.ca-sessinsp-away', panel), tabAfter ? tabAfter.textContent : 'no open drawer tab');
    check('and the header button stays visible as Show its window', popBtn.getAttribute('aria-label') === 'Show its window' && popBtn.getAttribute('aria-pressed') === 'true', popBtn.getAttribute('aria-label'));

    var before = calls('session_window').length;
    popBtn.click();
    await until(function () { return calls('session_window').length > before; }, 3000, 'its window brought forward');
    check('clicking it again brings its window forward, with the keyboard', last('session_window').key === key && last('session_window').keys === true);

    var labels = await menuOf(q('.ca-sessinsp-top', panel));
    check('its menu offers Show its window, not to pop it out again', labels.indexOf('Show its window') >= 0 && labels.indexOf('Open in its own window') < 0, labels.join(' | '));

    // When the popped-out window closes, the engine emits session-windows without this key.
    window.__keptSessions = [];
    window.__emit('session-windows', []);
    await until(function () { return q('.ca-sessinsp-popout', panel) && !q('.ca-sessinsp-popout.is-on', panel); }, 3000, 'Pop out back to inactive');
    check('once its window closes, the header button returns to Pop out', q('.ca-sessinsp-popout', panel).getAttribute('aria-label') === 'Pop out');

    labels = await menuOf(q('.ca-sessinsp-top', panel));
    check('its menu offers Open in its own window again', labels.indexOf('Open in its own window') >= 0, labels.join(' | '));
    before = calls('session_window').length;
    menuItem('Open in its own window')();
    await until(function () { return calls('session_window').length > before; }, 3000, 'the menu’s window');
    check('which pops it out too', last('session_window').key === key);
    await until(function () { return q('.ca-sessinsp-popout.is-on', panel); }, 3000, 'out again');

    // A session that runs in Codealong's terminal can still switch to that terminal while popped out.
    var home = await window.__TAURI_INTERNALS__.invoke('terminal_open', { key: key, folder: '/Users/me/projects/northwind-app', command: null });
    window.__terminals[key] = window.__terminals[key].map(function (t) { return t.id === home.id ? Object.assign({}, t, { hosts: true, title: '✳ Claude Code' }) : t; });
    await window.__pushSides();
    var view = await until(function () { return q('.ca-sessview', panel); }, 5000, 'the switch to its terminal');
    check('one that runs in Codealong’s terminal keeps the switch alongside its conversation and drawer', !!q('.ca-thread', panel) && !!q('.ca-termdrawer.is-open .ca-termtab.is-active', panel));
    button(view, /Terminal/).click();
    await until(function () { return q('.ca-sessterm .ca-term-field', panel); }, 5000, 'its terminal in the panel');
    check('and Terminal shows that terminal here while the pop-out stays open', !!q('.ca-sessinsp-popout.is-on', panel) && !q('.ca-sessinsp-away', panel));
  }

  async function inKept() {
    var card = await until(function () { return q('[data-shows-session]'); }, 30000, 'the kept session');
    var key = card.getAttribute('data-shows-session');
    var toMain = await until(function () { return q('.ca-sessinsp-tomain', card); }, 5000, 'Main window in its header');
    check('Main window says Open in main window', toMain.getAttribute('aria-label') === 'Open in main window', toMain.getAttribute('aria-label'));
    toMain.click();
    await until(function () { return calls('show_main').length; }, 3000, 'show_main');
    var shown = last('show_main');
    check('it brings the main window forward on the session and leaves this window open', shown.reveal && shown.reveal.kind === 'session' && shown.reveal.key === key && calls('kept_close').length === 0, JSON.stringify(shown));
    var labels = await menuOf(q('.ca-sessinsp-top', card));
    check('its menu says Open in main window too', labels.indexOf('Open in main window') >= 0 && labels.indexOf('Put back in main window') < 0, labels.join(' | '));

    // Codealong runs it: Show in main window focuses the main window via show_main (without
    // open_from_bar marking it seen) and leaves this window open.
    window.__hostedKey = key;
    await window.__pushSides();
    await until(function () { return !q('.ca-sessinsp-tomain', card); }, 5000, 'the session as one Codealong runs');
    labels = await menuOf(q('.ca-sessinsp-top', card));
    var beforeShow = calls('show_main').length;
    var show = menuItem('Show in main window');
    if (!show) throw new Error('no Show in main window in ' + labels.join(' | '));
    show();
    await until(function () { return calls('show_main').length > beforeShow; }, 3000, 'show_main from Show in main window');
    var hostedShown = last('show_main');
    check('Show in main window focuses the main window via show_main without open_from_bar or closing', hostedShown.reveal && hostedShown.reveal.kind === 'session' && hostedShown.reveal.key === key && calls('open_from_bar').length === 0 && calls('kept_close').length === 0, JSON.stringify(hostedShown));
  }

  function button(root, words) {
    var b = all('button', root).filter(function (x) { return words.test(x.textContent); })[0];
    if (!b) throw new Error('no button ' + words);
    return b;
  }
})();
