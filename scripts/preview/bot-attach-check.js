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
  until(function () { return q('.ca-orchestrators .ca-botsband-face') && plainRow(); }, 20000, 'bot face and local session row')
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
      var input = q('input:not([type="checkbox"])', dlg);
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Watch CI and land when green');
      input.dispatchEvent(new Event('input', { bubbles: true }));
      buttonOf(dlg, 'Put under bot').click();
      return until(function () { return sent('attach_bot_session').length === 1 && !dialog(); }, 5000, 'attached');
    })
    .then(function () {
      var call = sent('attach_bot_session')[0];
      check('sent bot, note, and wake=true', call.bot === 'b-rel' && call.note === 'Watch CI and land when green' && call.wake === true, JSON.stringify(call));
      done();
    }, stopped);
})();
