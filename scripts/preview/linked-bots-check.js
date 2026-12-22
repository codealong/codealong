// A bot without a session on a linked machine and the local bot's helper picker.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/linked-bots-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/linked-bots-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var botId, sent;
  mockInvoke({
    devices: function (_, next) {
      return next().then(function (view) {
        var lane = view.lanes[0];
        var mac = view.devices.find(function (d) { return d.short === lane.device.short; });
        mac.delegation = mac.remoteControl = mac.online = true;
        botId = '@' + mac.short + ':b-1';
        view.bots = [{ id: botId, slug: 'builder', name: 'Builder', emoji: '🔧', prompt: '', folder: '', account: '', freshAfter: '1d',
          quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 0,
          waiting: 0, triggers: [], past: [], runs: [], notes: '', project: lane.project, worktree: lane.id }];
        return view;
      });
    },
    bot_op: function (args) { sent = args.op; return {}; },
  });
  (async function () {
    try {
      var face = await until(function () { return q('.ca-sidebot[aria-label*="Builder"]'); }, 20000, 'no remote bot');
      check('its row in the sidebar names its home machine', face.getAttribute('aria-label').includes('Mac mini'));
      face.click();
      var panel = await until(function () { return q('.ca-botinsp'); }, 5000, 'no remote conversation');
      check('the bot can be written to without a current session', !!q('.ca-composer-send', panel), panel.textContent);
      check('settings stay at home', !q('.ca-sessinsp-tools button[aria-label="More"]', panel));
      var field = q('.ca-botbox-text', panel);
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(field, 'Check the build');
      field.dispatchEvent(new Event('input', { bubbles: true }));
      await until(function () { return !q('.ca-composer-send', panel).disabled; }, 3000, 'send not enabled');
      q('.ca-composer-send', panel).click();
      await until(function () { return sent; }, 3000, 'no send');
      check('send targets the stable bot on its home machine', sent.id === botId && sent.op === 'send' && sent.text === 'Check the build', JSON.stringify(sent));
      // From another view, and from its settings, a click shows its conversation, not its settings.
      var shows = function () { return q('.ca-botinsp') && !q('.ca-botdlg') && /Builder/.test(q('.ca-sessinsp-title').textContent); };
      var nav = function (label) { return all('.ca-side .ca-nav').find(function (b) { return (q('.ca-nav-label', b) || {}).textContent === label; }); };
      nav('Todo').click();
      await until(function () { return nav('Todo').classList.contains('is-active'); }, 3000, 'Todo');
      q('.ca-sidebot[aria-label*="Builder"]').click();
      await until(shows, 5000, 'its conversation, from Todo');
      check('a click from another view shows its conversation', shows());
      all('.ca-sessinsp-links button').find(function (b) { return /bot:builder/.test(b.textContent); }).click();
      var page = await until(function () { return q('.ca-botdlg.is-page'); }, 5000, 'its settings');
      q('.ca-dialog-head .ca-btn', page).click();
      await until(shows, 5000, 'its conversation, from its settings');
      check('and so does Open conversation in its settings', shows());
      q('.ca-side-newbot').click();
      var select = await until(function () { return q('select[aria-label="Where helpers run"]'); }, 5000, 'no helper placement');
      check('local by default', select.value === '');
      check('automatic and specific machines available', !!q('option[value="auto"]', select) && /Mac mini/.test(select.textContent), select.textContent);
      select.value = 'auto';
      select.dispatchEvent(new Event('change', { bubbles: true }));
      await wait(100);
      check('automatic placement chosen', select.value === 'auto');
      done();
    } catch (e) { stopped(e); }
  })();
})();
