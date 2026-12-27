// Checks putting an existing session under a bot (bots.ts `underBotMenu`, BotAttach.tsx):
// a local session's menu has Put under bot, choosing a bot opens the dialog with an optional note
// and Tell now toggle, and submitting calls `attach_bot_session`.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-attach-check.js
// @fixture-run: PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/bot-attach-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  var dialog = function () { return q('.ca-botattach'); };
  var buttonOf = function (root, text) { return all('button', root).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var plainRow = function () {
    return all('.ca-sessionlist .ca-lane.is-agent').filter(function (el) {
      return !el.classList.contains('is-nested') && !el.classList.contains('is-away');
    })[0];
  };
  say('bot attach check: waiting for a local session row');
  until(function () { return q('.ca-sidebot') && plainRow(); }, 20000, 'a bot in the sidebar and a local session’s row')
    .then(function () {
      rightClick(plainRow());
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      var under = labels.filter(function (l) { return /^Put under bot › /.test(l); });
      check('session menu offers Put under bot submenu', under.length >= 2, labels.join(' | '));
      var pick = menuItem('Put under bot › Release captain') || menuItem(under[0]);
      pick();
      return until(dialog, 5000, 'Put under bot dialog');
    })
    .then(function (dlg) {
      check('dialog names the bot', /Put under Release captain/.test(dlg.textContent), dlg.textContent.slice(0, 200));
      check('no boundary box when session is not in a boundary', !q('.ca-botattach-boundary', dlg));
      var input = q('input:not([type="checkbox"])', dlg);
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Watch CI and land when green');
      input.dispatchEvent(new Event('input', { bubbles: true }));
      buttonOf(dlg, 'Put under bot').click();
      return until(function () { return sent('attach_bot_session').length === 1 && !dialog(); }, 5000, 'attached');
    })
    .then(function () {
      var call = sent('attach_bot_session')[0];
      check('sent bot, note, and wake=true without allowBoundary', call.bot === 'b-rel' && call.note === 'Watch CI and land when green' && call.wake === true && !call.allowBoundary, JSON.stringify(call));
      // Open again with a boundary returned by bot_boundary_check to verify the inline override.
      window.__BOT_BOUNDARY__ = ['work'];
      rightClick(plainRow());
      return wait(100);
    })
    .then(function () {
      var pick = menuItem('Put under bot › Release captain') || menuItem(menuLabels().filter(function (l) { return /^Put under bot › /.test(l); })[0]);
      pick();
      return until(function () { return dialog() && q('.ca-botattach-boundary', dialog()); }, 5000, 'boundary note in dialog');
    })
    .then(function () {
      var dlg = dialog();
      var box = q('.ca-botattach-boundary', dlg);
      check('shows boundary callout unchecked by default', /Boundary: work/.test(box.textContent) && !box.classList.contains('is-allowed'), box.textContent);
      q('input[type="checkbox"]', box).click();
      return until(function () { return q('.ca-botattach-boundary.is-allowed', dlg); }, 3000, 'override ticked');
    })
    .then(function () {
      var dlg = dialog();
      buttonOf(dlg, 'Put under bot').click();
      return until(function () { return sent('attach_bot_session').length === 2 && !dialog(); }, 5000, 'attached with override');
    })
    .then(function () {
      var call = sent('attach_bot_session')[1];
      check('sent allowBoundary=true when override ticked', call.bot === 'b-rel' && call.allowBoundary === true, JSON.stringify(call));
      done();
    }, stopped);
})();
