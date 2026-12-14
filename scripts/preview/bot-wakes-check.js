// A linked bot opens its own schedule list and sends an edit back to its machine.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/bot-wakes-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  const id = '@9f8e7d6c5b:b-watch';
  const wake = {
    id: 's-wake', name: 'Weekday sweep', when: { kind: 'time', rule: 'weekdays at 9am' },
    run: { to: 'bot', bot: 'b-watch', prompt: 'Look for new advisories.', folder: '' },
    onlyIf: '', paused: false, updatedAt: 120, createdAt: 10, catchUp: true, notes: true, once: false,
  };
  mockInvoke({
    devices: async (_, next) => {
      const view = await next();
      const lane = view.lanes[0];
      const bot = { id, name: 'Patrol', slug: 'patrol', emoji: '🔎', n: 3, current: true, paused: false };
      lane.sessions[0].bot = bot;
      view.bots = [{ ...bot, session: lane.sessions[0].key, worktree: lane.id, project: lane.project, triggers: [], past: [], waiting: 0, attached: [], dashboards: [], asks: [] }];
      return view;
    },
    bot_schedules: ({ save }) => [save || wake, { ...wake, id: 's-2', name: 'Weekly summary', paused: true }, { ...wake, id: 's-3', name: 'Check the release', when: { kind: 'fired' } }],
  });
  const row = await until(() => q('.ca-orchestrators [id*="::@9f8e7d6c5b:"]'), 20000, 'linked bot');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => all('.ca-sessinsp-head .ca-botchip').find((e) => /bot:patrol/.test(e.textContent)), 5000, 'linked bot chip')).click();
  const first = await until(() => q('.ca-scheddlg .ca-botface-trigger'), 5000, 'its schedules');
  check('only the chosen bot was requested', sent('bot_schedules').length === 1 && sent('bot_schedules')[0].bot === id);
  check('the home and pause state show', /Mac mini/.test(q('.ca-scheddlg').textContent) && /Paused/.test(q('.ca-scheddlg').textContent));
  first.click();
  await until(() => q('[aria-label="What it asks of the bot"]'), 5000, 'schedule editor');
  check('it cannot be redirected', !q('[aria-label="The bot it wakes"]') && q('[aria-label="Only if this command succeeds and prints something"]').readOnly);
  const name = q('.ca-scheddlg input');
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(name, 'Morning sweep');
  name.dispatchEvent(new Event('input', { bubbles: true }));
  q('.ca-scheddlg button[type="submit"]').click();
  await until(() => q('.ca-scheddlg .ca-botface-trigger'), 5000, 'return to schedules');
  const saved = sent('bot_schedules').filter((a) => a.save);
  check('saves on its own machine only', saved.length === 1 && saved[0].bot === id && saved[0].save.name === 'Morning sweep' && saved[0].save.updatedAt === 120 && !sent('schedule_op').length);
  done();
})().catch(stopped);
