// Opens Bot settings for a bot on a linked machine (LinkedBot.tsx), with its settings and the
// schedules that wake it answered as that machine would, for a screenshot of its Settings; with
// `window.__BOT_TAB__ = 'work'` or `'notes'` set before, Its work or its Notes; with `window.__BOT_OLD__ = true`, what a
// machine from before linked settings answers.
//   PREVIEW_FIXTURE=1 PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_INIT=scripts/preview/linked-bot-init.js PREVIEW_NAME=linked-bot scripts/preview.sh sessions
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  var id = '@9f8e7d6c5b:b-watch';
  var folder = '';
  var wake = {
    id: 's-wake', name: 'Weekday sweep of new advisories across every Northwind repo', when: { kind: 'time', rule: 'weekdays at 9am' },
    run: { to: 'bot', bot: 'b-watch', prompt: 'Look for new advisories.', folder: '' },
    onlyIf: '', paused: false, updatedAt: 120, createdAt: 10, catchUp: true, notes: true, once: false,
  };
  mockInvoke({
    devices: function (_, next) {
      return next().then(function (view) {
        var lane = view.lanes[0];
        folder = lane.path;
        var bot = { id: id, name: 'Patrol', slug: 'patrol', emoji: '🔎', n: 3, current: true, paused: false };
        lane.sessions[0].bot = bot;
        view.bots = [Object.assign({}, bot, { session: lane.sessions[0].key, worktree: lane.id, project: lane.project, triggers: [], past: [], waiting: 0, attached: [], dashboards: [], asks: [] })];
        return view;
      });
    },
    bot_settings: function () {
      if (window.__BOT_OLD__) return Promise.reject('Update Codealong on Mac mini to change this bot from here.');
      return {
        id: id, slug: 'patrol', name: 'Patrol', emoji: '🔎', folder: folder, account: 'claude', freshAfter: '1d', quiet: true, paused: false,
        prompt: 'You keep watch over Northwind’s deploys and advisories. Read what changed since your notes, say what needs a look, and keep your notes short.',
        may: { send: true, start: true, wake: false }, createdAt: 10, updatedAt: 120,
      };
    },
    bot_notes: function () {
      return { text: BOT_NOTES, clipped: false, at: Date.now() - 2 * 3600e3 };
    },
    bot_schedules: function () {
      return [
        wake,
        Object.assign({}, wake, { id: 's-2', name: 'Weekly summary', paused: true }),
        Object.assign({}, wake, { id: 's-3', name: 'Check the release', when: { kind: 'fired' } }),
        Object.assign({}, wake, { id: 's-4', name: 'Migration dry run', finishedAt: 1, once: true }),
      ];
    },
  });
  var step = 0;
  var tick = setInterval(function () {
    if (step === 0) {
      var row = document.querySelector('.ca-orchestrators [id*="::@9f8e7d6c5b:"]');
      if (!row) return;
      row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      step = 1;
    } else if (step === 1) {
      var face = Array.prototype.filter.call(document.querySelectorAll('.ca-panelhead .ca-botmark'), function (c) { return /bot:patrol/.test(c.title); })[0];
      if (!face) return;
      face.click();
      step = 2;
      if (!window.__BOT_TAB__) clearInterval(tick);
    } else if (step === 2) {
      var tab = document.querySelector('#ca-botdlg-' + window.__BOT_TAB__ + '-tab');
      if (!tab) return;
      tab.click();
      clearInterval(tick);
    }
  }, 50);
})();
