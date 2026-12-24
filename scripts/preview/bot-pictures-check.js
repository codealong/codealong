// Checks the pictures a bot on another machine shows you (BotWords.tsx): in what it asks you, over
// the box, and in its conversation, each asked of its machine by the bot and when it said it, since
// what a bot says is in no session's record, then shown in place with its caption, no wider than
// what it's in.
// @fixture-run: PREVIEW_EMBLEMS=drawn PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/bot-pictures-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_EMBLEMS=drawn PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/bot-pictures-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  const now = Date.now();
  const looks = '/Users/me/projects/kestrel/out/looks.png';
  const first = '/Users/me/projects/kestrel/out/first.png';
  const [posted, askedAt] = [now - 40 * 60e3, now - 4 * 60e3];
  const asked = [];
  let key, bot;
  mockInvoke({
    // devices-sample.json shows the board's second worktree with sessions as the Mac mini's: its
    // first session is a bot's.
    devices: async (_, next) => {
      const view = await next();
      const lane = view.lanes.find((l) => l.sessions.length > 0);
      const s = lane.sessions[0];
      const short = lane.device.short;
      const mini = view.devices.find((d) => d.short === short);
      mini.online = mini.remoteControl = mini.delegation = true;
      const id = `@${short}:b-kes`;
      key = s.key;
      bot = `@${short}:bot:b-kes`;
      s.bot = { id, slug: 'kestrel', name: 'Kestrel', emoji: '🪁', n: 3, current: true, paused: false };
      Object.assign(s, { status: 'needs', needs: null });
      const ask = {
        id: 'ask-looks', at: askedAt, session: key, title: 'The welcome page’s two looks',
        text: `Here are both, at the same size.\n\n![Left: today’s. Right: the new one](${looks})\n\n- **The new one:** quieter, with one button.\n- **Today’s, tidied:** the same page with half the words.`,
        questions: [{ question: 'Which should go in?', header: null, multiSelect: false, form: null, options: [{ label: 'The new one', description: 'In every size.', recommended: true }, { label: 'Today’s, tidied', description: 'In the sizes it has.' }] }],
      };
      view.bots = [{ id, slug: 'kestrel', name: 'Kestrel', emoji: '🪁', prompt: '', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 3, session: key, kept: key, waiting: 0, triggers: [], past: [], runs: [], notes: '', said: askedAt, asks: [ask], project: lane.project, worktree: lane.id }];
      return view;
    },
    bot_conversation: () => ({
      start: 0,
      entries: [
        { kind: 'post', at: posted, session: key, n: 3, text: `A first try at the welcome page:\n\n![The first try](${first})\n\nTwo looks to pick from are on their way.` },
        { kind: 'ask', id: 'ask-looks', at: askedAt, session: key, n: 3, title: 'The welcome page’s two looks', text: `Here are both, at the same size.\n\n![Left: today’s. Right: the new one](${looks})`, questions: [{ question: 'Which should go in?', options: [], multiSelect: false }] },
      ],
    }),
    session_picture: (args) => {
      asked.push(args);
      return Promise.resolve('moon.png');
    },
  });

  const row = await until(() => key && q(`[id$="::${key}"]`), 20000, 'the bot’s session on the Mac mini');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  const tray = await until(() => q('.ca-sessinsp .ca-botask-tray'), 10000, 'what it asks you');
  const drawn = (within) => all('.ca-md-img img', within).filter((i) => i.complete && i.naturalWidth > 0);
  await until(() => drawn(tray).length === 1 && drawn(q('.ca-botconv')).length === 2, 10000, 'its pictures').catch(() => {});
  check('what it asks you has its picture', drawn(tray).length === 1, tray.textContent.slice(0, 200));
  check('so do its message and its ask in the conversation', drawn(q('.ca-botconv')).length === 2, q('.ca-botconv').textContent.slice(0, 200));
  check('none is only named as on its machine', !/on the session’s machine/.test(q('.ca-sessinsp').textContent));
  const by = asked.map((a) => `${a.key} ${a.cursor} ${a.n} ${a.path}`);
  const ways = [`${bot} ${posted} 4294967294 ${first}`, `${bot} ${askedAt} 4294967294 ${looks}`];
  check('each is asked for by the bot and when it said it', by.length >= 2 && ways.every((w) => by.includes(w)) && by.every((w) => ways.includes(w)), by.join('\n'));
  const [box, img] = [tray.getBoundingClientRect(), drawn(tray)[0]?.getBoundingClientRect()];
  check('a picture keeps within the card, its caption under it', !!img && img.left >= box.left && img.right <= box.right && /Left: today’s/.test(q('.ca-md-img-cap', tray)?.textContent || ''), img && `${Math.round(img.left)}–${Math.round(img.right)} in ${Math.round(box.left)}–${Math.round(box.right)}`);
  check('its answers still show under it', all('.ca-question-choice', tray).length === 2);
  done();
})().catch(stopped);
