// Shows a session on a Mac that's away (src/away.ts), for a screenshot: its last page, as this Mac
// kept it, over the line that says so. With `window.__AWAY_SHOW__` set before: 'working', it was at
// work when last seen; 'draft', with a message written for later; 'words', never read here, asking
// something; 'tailnet', this Mac being the one that's off; 'unlinked', the Mac connected and this one
// forgotten there; 'bot', a bot's conversation, and 'bot-words' one never read here.
// remote-thread-check.js checks what these show.
//   PREVIEW_FIXTURE=1 PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_INIT=scripts/preview/remote-away-init.js PREVIEW_NAME=remote-away scripts/preview.sh sessions
(function () {
  var show = window.__AWAY_SHOW__ || 'read';
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  var MINI = '9f8e7d6c5b';
  var MIN = 60e3;
  var now = Date.now();
  var bot = /^bot/.test(show);
  var unread = show === 'words' || show === 'tailnet' || show === 'bot-words';
  var picked = null;
  var stands = { online: show === 'unlinked', linkedBack: show !== 'unlinked', cutOff: show === 'tailnet' ? 'tailnet' : undefined, lastSeen: now - 12 * MIN };
  var refused = function () { return Promise.reject('Mac mini isn’t connected; it was last seen 12m ago.'); };
  mockInvoke({
    devices: function (_, next) {
      return next().then(function (view) {
        view.devices.forEach(function (d) { if (d.short === MINI) Object.assign(d, stands); });
        var lane = view.lanes.filter(function (l) { return l.device.short === MINI; })[0];
        view.lanes.forEach(function (l) { if (l.device.short === MINI) l.device = Object.assign({}, l.device, { online: false, lastSeen: stands.lastSeen }); });
        var s = lane.sessions[0];
        Object.assign(s, {
          title: bot ? 'Patrol' : 'Retry the checkout once', archived: false, snoozedUntil: undefined, raised: undefined, cutOff: undefined, insight: undefined,
          status: show === 'working' ? 'working' : show === 'words' ? 'needs' : 'unread', asks: show === 'words',
          statusSince: now - 14 * MIN, lastActivity: now - 14 * MIN,
          excerpt: show === 'words' ? 'The lock is released twice when a payment times out. Should the retry wait for the first release, or take a lock of its own?' : 'The retry waits for the lock now, and the timeout test passes. I haven’t run the load test.',
        });
        if (bot) {
          var b = { id: '@' + MINI + ':b-watch', name: 'Patrol', slug: 'patrol', emoji: '🔎', n: 3, current: true, paused: false };
          s.bot = b;
          view.bots = [Object.assign({}, b, { session: s.key, worktree: lane.id, project: lane.project, triggers: [], past: [], waiting: 0, attached: [], dashboards: [], asks: [], said: now - 14 * MIN })];
        }
        picked = { key: s.key, row: 'row-' + lane.id + '::' + s.key };
        return view;
      });
    },
    session_page: function (args, next) {
      if (!picked || args.key !== picked.key) return next();
      if (unread) return refused();
      var item = function (n, kind, text, more) { return Object.assign({ at: now - (40 - n) * MIN, kind: kind, text: text, failed: false, cursor: 20 + n, n: 0 }, more); };
      return {
        before: 20, after: 60,
        items: [
          item(1, 'you', 'Checkout charges twice when the first request times out. Can you find out why?'),
          item(4, 'agent', 'The retry starts before the first request lets go of its lock, so both go through. I’ll have it wait.'),
          item(6, 'tool', 'Edit retry.ts', { name: 'Edit', output: 'Updated' }),
          item(26, 'agent', 'The retry waits for the lock now, and the timeout test passes. I haven’t run the load test.'),
        ],
      };
    },
    bot_conversation: function () {
      if (unread) return refused();
      return { start: 6, total: 8, entries: [
        { kind: 'you', at: now - 50 * MIN, text: 'Anything I should look at today?' },
        { kind: 'reply', at: now - 49 * MIN, session: picked.key, n: 3, from: now - 50 * MIN, heard: now - 50 * MIN, text: 'One advisory touches the API: the image library, fixed in 4.2. A helper is on it, and the rest of the lockfile is clean.' },
      ] };
    },
  });
  var tick = setInterval(function () {
    var row = picked && (document.getElementById(picked.row) || document.querySelector('[id$="::' + picked.key + '"]'));
    if (!row) return;
    var box = document.querySelector('.ca-sessinsp .ca-composer-field textarea');
    if (!document.querySelector('.ca-sessinsp .ca-thread-away')) {
      if (!row.dataset.pressed) row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      row.dataset.pressed = '1';
      return;
    }
    clearInterval(tick);
    if (show !== 'draft' || !box) return;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'Run the load test too, with 200 checkouts at once');
    box.dispatchEvent(new Event('input', { bubbles: true }));
  }, 50);
})();
