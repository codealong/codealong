// Checks the pictures a reply shows in the conversation of a session on another machine
// (LocalImage.tsx `AwayImage`, awayPictures.ts): each is asked of that machine by where the reply
// is and the path it writes, named as on the session's machine until it has come, then shown in
// place with its caption; one that didn't come says why, with Try again, which asks again. One
// that comes above what you're reading takes its room without moving what you read.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_EMBLEMS=drawn PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/remote-pictures-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  // devices-sample.json shows the board's second worktree with sessions as the Mac mini's.
  const xhr = new XMLHttpRequest();
  xhr.open('GET', './board.json', false);
  xhr.send();
  const lanes = JSON.parse(xhr.responseText).lanes.filter((l) => !l.hidden && l.sessions.length > 0);
  const key = '@9f8e7d6c5b:' + lanes[1].sessions[0].key;
  const dir = '/Users/me/Library/Application Support/Codealong/files/';
  const comes = dir + 'Team Channel.png';
  const refused = dir + 'Team-DM.png';
  const at = Date.now() - 600e3;
  const said = (kind, text, cursor) => ({ at: at + cursor * 1000, kind, text, failed: false, cursor, n: 0 });
  const filler = (i) => said('agent', Array.from({ length: 8 }, (_, j) => `Step ${i}.${j}: the channel list reads its members from the team, then marks each unread thread.`).join('\n\n'), 500 + i);
  const page = {
    before: null,
    after: 900,
    // Each reply a turn of its own, so none is folded away under the one after it.
    items: [said('you', 'Can you mock the team view first?', 100), said('agent', `Here it is:\n\n![Team channel](${comes})\n\n![Direct messages](<${refused}>)\n\nThe rest follows.`, 400)].concat(...[1, 2, 3, 4, 5, 6].map((i) => [said('you', `And step ${i}?`, 450 + i), filler(i)])),
  };
  let release = null;
  const arrived = new Promise((r) => (release = r));
  const asked = [];
  mockInvoke({
    session_page: (args, next) => (args.key === key ? page : next()),
    session_picture: (args, next) => {
      if (args.key !== key) return next();
      asked.push(args);
      // The picture that comes waits until the check lets it; the other's Mac is from before.
      if (args.path === comes) return arrived.then(() => 'moon.png');
      return Promise.reject("Update Codealong on Mac mini to show the pictures in its sessions' replies here.");
    },
  });

  const row = await until(() => q('[id$="::' + key + '"]'), 20000, "the Mac mini's session");
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  await until(() => q('.ca-thread'), 10000, 'its conversation');
  const lines = () => all('.ca-thread .ca-md-img .ca-desc-noimg');
  await until(() => lines().length === 2 && /Update Codealong/.test(lines()[1].textContent), 10000, 'both pictures named');
  check('each picture is asked for by where the reply is and the path it writes', asked.length === 2 && asked.every((a) => a.cursor === 400 && a.n === 0) && asked[0].path === comes && asked[1].path === refused, JSON.stringify(asked));
  check("one that hasn't come is named as on the session's machine", /Team channel · on the session’s machine/.test(lines()[0].textContent), lines()[0].textContent);
  check("one that can't come says why, with Try again", /Direct messages · Update Codealong on Mac mini/.test(lines()[1].textContent) && /Try again/.test(lines()[1].textContent), lines()[1].textContent);

  // Read further down, the pictures above out of sight, then have the first one come. The
  // conversation is the one showing now: the first drawn gave way to it as it was read.
  const thread = q('.ca-thread .ca-md-img').closest('.ca-thread');
  const anchor = all('.ca-thread-agent', thread)[4];
  if (!anchor) throw new Error('only ' + all('.ca-thread-agent', thread).length + ' replies shown');
  thread.scrollTop = anchor.offsetTop - thread.offsetTop - 40;
  await wait(300);
  const before = anchor.getBoundingClientRect().top;
  const block = lines()[0].closest('.ca-md-img');
  const pictureAbove = block.getBoundingClientRect().bottom < thread.getBoundingClientRect().top;
  const top = thread.scrollTop;
  release();
  const img = await until(() => {
    const i = q('.ca-md-img img', thread);
    return i && i.complete && i.naturalWidth > 0 ? i : null;
  }, 10000, 'the picture from the Mac mini');
  await wait(500);
  const moved = Math.round(anchor.getBoundingClientRect().top - before);
  check('the picture shows where the reply put it, with its caption', /moon\.png/.test(img.getAttribute('src')) && img.getAttribute('alt') === 'Team channel' && /Team channel/.test(q('.ca-md-img-cap', thread)?.textContent || ''));
  check('the picture was above what was being read', pictureAbove);
  check("what you read stays where it was as the picture above it takes its room", Math.abs(moved) <= 1, `moved ${moved}px; the view scrolled ${Math.round(thread.scrollTop - top)}px for a picture ${img.offsetHeight}px high`);

  const again = q('.ca-desc-noimg .ca-linkbtn', thread);
  again.click();
  await until(() => asked.length === 3, 5000, 'asked again');
  check('Try again asks again', asked[2].path === refused);
  done();
})().catch(stopped);
