// Checks making a bot of a session of yours (SessionsView.tsx `botDropAt`, BotDialog.tsx `from`): a
// session's row dragged onto the Bots heading in Sessions, or onto New bot in the sidebar, says Make
// it a bot, and let go there opens a new bot's page filled in from it; nothing is made until Make
// bot, which takes the session on as the bot's first; a helper isn't taken, and the row's menu has
// it too.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-of-session-check.js
// @fixture-run: PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/bot-of-session-check.js
(function () {
  window.__BOTS__ = { asks: true };
  localStorage.setItem('codealong.project', 'All projects');
  var KEY = 'claude:claude2:search-ranking';
  var pointer = function (target, type, x, y) {
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  };
  var middle = function (el) { var r = el.getBoundingClientRect(); return [r.left + Math.min(r.width / 2, 60), r.top + r.height / 2]; };
  var row = function () { return q('.ca-sessionlist [id$="::' + KEY + '"]'); };
  var ghost = function () { return (q('.ca-dragghost') || {}).textContent || ''; };
  /** Holds `el` over `over`, and says what the drag shows there; `drop` lets go. */
  var hold = async function (el, over) {
    var a = middle(el), b = middle(over);
    pointer(el, 'pointerdown', a[0], a[1]);
    pointer(window, 'pointermove', a[0], a[1] - 12);
    pointer(window, 'pointermove', b[0], b[1]);
    await wait(50);
    return { says: ghost(), lit: all('.is-drop').length > 0, drop: function () { pointer(window, 'pointerup', b[0], b[1]); } };
  };
  var made = function () { return sent('bot_op').filter(function (a) { return a.op && a.op.op === 'adopt'; }); };
  var page = function () { return q('.ca-botdlg.is-page'); };
  say('bot of session check: waiting for Sessions');
  (async function () {
    try {
      await until(function () { return row() && q('.ca-bots-head') && q('.ca-orchestrators .ca-lane.is-nested'); }, 20000, 'a session of yours, and Bots');
      var title = q('.ca-agentline-title', row()).textContent;
      // The dragged row isn't what's under the pointer: the heading is, once it's scrolled to.
      q('.ca-bots-head').scrollIntoView();
      var held = await hold(row(), q('.ca-bots-head'));
      check('over the Bots heading it says what letting go does, and shows where', /Make it a bot/.test(held.says) && held.lit, held.says);
      held.drop();
      var p = await until(page, 5000, 'the new bot’s page');
      check('named for the session', q('.ca-botdlg-name', p).value === title, q('.ca-botdlg-name', p).value);
      check('saying the session goes on as its first', q('.ca-dialog-lede', p).textContent.indexOf('“' + title + '” goes on as its first') >= 0, q('.ca-dialog-lede', p).textContent);
      check('with a standing prompt to change', q('textarea', p).value.indexOf(title) >= 0);
      check('starting its later sessions in the main checkout', /main checkout/.test(p.textContent), p.textContent.slice(0, 500));
      check('and nothing made yet', made().length === 0);
      q('.ca-panelback', p).click();
      await until(function () { return !page(); }, 3000, 'left without asking');

      var over = await hold(row(), q('.ca-side-newbot'));
      check('New bot in the sidebar takes one too', /Make it a bot/.test(over.says), over.says);
      over.drop();
      p = await until(page, 5000, 'the page again');
      all('button[type="submit"]', p).find(function (b) { return b.textContent.trim() === 'Make bot'; }).click();
      await until(function () { return made().length === 1 && !page(); }, 5000, 'the bot made');
      check('made of that session', made()[0].op.session === KEY && made()[0].op.bot.name === title, JSON.stringify(made()[0]));
      await until(function () { return (q('.ca-sessinsp-title') || {}).textContent && q('.ca-sessinsp-title').textContent.indexOf(title) >= 0; }, 5000, 'the session shown');

      var helper = await hold(q('.ca-orchestrators .ca-lane.is-nested'), q('.ca-bots-head'));
      check('a helper isn’t made one', !/Make it a bot/.test(helper.says), helper.says);
      pointer(window, 'pointercancel', 0, 0);
      rightClick(row());
      await wait(100);
      check('its menu has it too', menuLabels().indexOf('Make it a bot…') >= 0, menuLabels().join(' | '));
      menuItem('Make it a bot…')();
      await until(page, 5000, 'the page, from the menu');
      done();
    } catch (e) { stopped(e); }
  })();
})();
