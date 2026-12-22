// A linked bot opens Bot settings read from its machine, its schedules under Its work, each edit
// sent back to that machine, as Rename… in its menu is, and nothing in the dialog runs off its right edge.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/bot-wakes-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  const id = '@9f8e7d6c5b:b-watch';
  const wake = {
    id: 's-wake', name: 'Weekday sweep of new advisories across every Northwind repo', when: { kind: 'time', rule: 'weekdays at 9am' },
    run: { to: 'bot', bot: 'b-watch', prompt: 'Look for new advisories.', folder: '' },
    onlyIf: '', paused: false, updatedAt: 120, createdAt: 10, catchUp: true, notes: true, once: false,
  };
  const home = {
    id, slug: 'patrol', name: 'Patrol', emoji: '🔎', prompt: 'Keep watch over the deploys.', folder: '', account: '', freshAfter: '1d',
    quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 10, updatedAt: 40,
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
    bot_settings: ({ save }) => (save ? { ...save, updatedAt: 50 } : home),
    bot_schedules: ({ save }) => [save || wake, { ...wake, id: 's-2', name: 'Weekly summary', paused: true }, { ...wake, id: 's-3', name: 'Check the release', when: { kind: 'fired' } }],
  });
  // Whether anything in the dialog's body runs past its right edge, as the list's when words did.
  const spills = () => {
    const body = q('.ca-botdlg .ca-dialog-body');
    const edge = body.getBoundingClientRect().right;
    const past = all('.ca-botdlg .ca-dialog-body *').filter((e) => e.getBoundingClientRect().right > edge + 0.5).map((e) => e.className || e.tagName);
    return body.scrollWidth > body.clientWidth + 1 || past.length ? `${body.scrollWidth} > ${body.clientWidth}: ${past.slice(0, 5).join(', ')}` : '';
  };
  const row = await until(() => q('.ca-orchestrators [id*="::@9f8e7d6c5b:"]'), 20000, 'linked bot');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => all('.ca-sessinsp-head .ca-botchip').find((e) => /bot:patrol/.test(e.textContent)), 5000, 'linked bot chip')).click();
  const name = await until(() => q('.ca-botdlg input[aria-label="Its name"]'), 5000, 'Bot settings');
  check('its settings come from its machine', sent('bot_settings').length === 1 && sent('bot_settings')[0].bot === id && !sent('bot_settings')[0].save, JSON.stringify(sent('bot_settings')));
  check('it is Bot settings, saying where it lives', q('.ca-botdlg h2').textContent === 'Bot settings' && /Lives on Mac mini/.test(q('.ca-botdlg .ca-dialog-lede').textContent));
  check('its prompt shows as its machine has it', name.value === 'Patrol' && /Keep watch over the deploys/.test(q('.ca-botdlg textarea').value));
  check('who it is, a move and deleting it stay there', q(`.ca-botdlg input[aria-label="What it's named by in a command or a message"]`).readOnly && !all('.ca-botdlg button').some((b) => /Delete bot/.test(b.textContent)) && !q('.ca-botdlg select[aria-label="Home machine"]'));
  check('nothing in its settings runs off the edge', !spills(), spills());

  q('#ca-botdlg-work-tab').click();
  const first = await until(() => q('.ca-botdlg .ca-botface-trigger'), 5000, 'its schedules');
  check('only the chosen bot’s schedules were requested', sent('bot_schedules').length === 1 && sent('bot_schedules')[0].bot === id);
  check('the home and pause state show', /Mac mini/.test(q('.ca-botdlg').textContent) && /Paused/.test(q('.ca-botdlg').textContent));
  check('each schedule’s when words show whole', all('.ca-botdlg .ca-botface-trigger .ca-sessinsp-kin-age').every((e) => e.scrollWidth <= e.clientWidth + 1));
  check('nothing in its work runs off the edge', !spills(), spills());
  first.click();
  await until(() => q('[aria-label="What it asks of the bot"]'), 5000, 'schedule editor');
  check('it cannot be redirected', !q('[aria-label="The bot it wakes"]') && q('[aria-label="Only if this command succeeds and prints something"]').readOnly);
  // Over its settings, which stay under it.
  const editor = q('.ca-scrim .ca-scheddlg');
  const schedName = q('input', editor);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(schedName, 'Morning sweep');
  schedName.dispatchEvent(new Event('input', { bubbles: true }));
  q('button[type="submit"]', editor).click();
  await until(() => !q('.ca-scrim') && q('.ca-botdlg .ca-botface-trigger'), 5000, 'back to its work');
  const savedWake = sent('bot_schedules').filter((a) => a.save);
  check('the schedule saves on its own machine only', savedWake.length === 1 && savedWake[0].bot === id && savedWake[0].save.name === 'Morning sweep' && savedWake[0].save.updatedAt === 120 && !sent('schedule_op').length);

  q('#ca-botdlg-settings-tab').click();
  const prompt = await until(() => q('.ca-botdlg textarea'), 5000, 'its settings again');
  prompt.focus();
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(prompt, 'Keep watch over the deploys and the advisories.');
  prompt.dispatchEvent(new Event('input', { bubbles: true }));
  // The prompt box keeps what's written as it's left (AgentPromptBox.tsx), as a click on Save leaves it.
  prompt.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  await wait(50);
  all('.ca-botdlg button[type="submit"]').find((b) => b.textContent === 'Save').click();
  await until(() => sent('bot_settings').some((a) => a.save), 5000, 'a save');
  const savedBot = sent('bot_settings').find((a) => a.save);
  check('its settings save on its own machine only', savedBot.bot === id && savedBot.save.prompt === 'Keep watch over the deploys and the advisories.' && savedBot.save.updatedAt === 40 && !sent('bot_op').length, JSON.stringify(savedBot));
  await until(() => !q('.ca-botdlg'), 5000, 'the dialog to close');

  // Rename… in its menu opens for one there too, and names the bot in its settings there.
  rightClick(q('.ca-sidebot[aria-label*="Patrol"]'));
  await wait(100);
  menuItem('Rename…')();
  const sheet = await until(() => q('.ca-renamedlg'), 5000, 'its rename sheet');
  const named = q('input', sheet);
  check('Rename… opens on the bot’s own name', /Rename bot/.test(sheet.textContent) && named.value === 'Patrol', named.value);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(named, 'Lookout');
  named.dispatchEvent(new Event('input', { bubbles: true }));
  await wait(50);
  q('button[type="submit"]', sheet).click();
  await until(() => sent('bot_settings').some((a) => a.save && a.save.name === 'Lookout'), 5000, 'the name saved there');
  check('and saves it on its machine', sent('bot_settings').at(-1).bot === id);
  done();
})().catch(stopped);
