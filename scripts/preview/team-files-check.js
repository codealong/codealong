// @fixture-run: PREVIEW_EMBLEMS=drawn PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json PREVIEW_INIT=scripts/preview/team-sessions-init.js PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/team-files-check.js
// A teammate's session shared with its files: its prompt's picture, the files
// its agent handed over, by name, and its reply's picture show and open as another of your
// machines' do, each asked of their computer by its place; other files it names aren't asked for,
// and one shared without its files says where its pictures are and asks for none.

// Sam's session (team-sessions-init.js), shared with its files: a prompt with a picture, the
// files its agent handed over, by name, and a reply that shows a picture and names files it doesn't
// share. Maya shares hers without files. PREVIEW_FILES' stand-ins are what comes from Sam's computer
// (`window.fromSam`, by the name each is asked for by), and PREVIEW_EMBLEMS=drawn's are the kept
// pictures. `window.teamFileAsks` has all that's asked of either.
(function () {
  var SITE = '/Users/me/projects/kestrel-site/';
  var SAM = 'team:Kestrel:laptop:s';
  var at = Date.now() - 6 * 60000;
  var entry = function (name, size, more) { return Object.assign({path: name, shown: name, name: name.split('/').pop(), kind: 'file', size: size, changed: at}, more || {}); };
  var handed = [entry('studio.jpg', 410000), entry('plan.jpg', 380000), entry('eye-level', 0, {kind: 'folder', holds: {images: 2, others: 0, bytes: 900000, peek: ['01-entry.jpg', '03-meeting-room.jpg'], names: ['01-entry.jpg', '03-meeting-room.jpg']}}), entry('README.md', 2100)];
  window.fromSam = {
    'studio.jpg': SITE + 'renders/07-drawing-studio.jpg', 'plan.jpg': SITE + 'renders/08-plan-room-and-sample-library.jpg', 'README.md': SITE + 'README.md',
    'eye-level/01-entry.jpg': SITE + 'renders/eye-level/01-entry.jpg', 'eye-level/03-meeting-room.jpg': SITE + 'renders/eye-level/03-meeting-room.jpg'
  };
  var pictures = {'images/0123456789abcdef.png': 'laptop.png', '/Users/sam/projects/mobile/after.png': 'tree.png'};
  window.teamFileAsks = [];
  var way = function (a) { return [a.path.replace(/\/$/, ''), a.entry].filter(Boolean).join('/'); };
  var theirs = function (answer) {
    return function (args, next) {
      if (String(args.key).indexOf('team:') !== 0) return next();
      window.teamFileAsks.push(args);
      return args.key === SAM ? answer(args) : Promise.reject('Its files aren’t shared with the team.');
    };
  };
  mockInvoke({
    session_page: function (args, next) {
      if (args.key !== SAM) return next();
      window.teamReads.push(args);
      return {before: null, after: at + 4000, items: [
        {at: at, kind: 'you', text: 'Set up the account screen like this\n\n![Pasted image](images/0123456789abcdef.png)', cursor: 100, n: 0},
        {at: at + 2000, kind: 'tool', text: 'Showed files', output: '', failed: false, cursor: 200, n: 1, sent: {files: ['studio.jpg', 'plan.jpg', 'eye-level/', 'README.md'], caption: 'The two finished views, and the rest at eye level'}},
        {at: at + 4000, kind: 'agent', text: 'The account screen is in:\n\n![After](/Users/sam/projects/mobile/after.png)\n\nIts key is in `/Users/sam/projects/mobile/.env`, and the layout in `src/account.tsx`.', cursor: 300, n: 0}
      ]};
    },
    session_files: theirs(function () { return {bundles: [{cursor: 200, n: 1, at: at + 2000, caption: 'The two finished views, and the rest at eye level', files: handed}]}; }),
    session_file_stat: theirs(function (args) {
      return args.files.map(function (f) { return pictures[f.path] ? entry(f.path, 21000) : handed.find(function (h) { return h.path === way(f); }) || (window.fromSam[way(f)] ? entry(way(f), 410000) : null); });
    }),
    session_folder: theirs(function (args) {
      var inside = Object.keys(window.fromSam).filter(function (n) { return n.indexOf('eye-level/') === 0; });
      return {folder: handed[2], entries: way(args.at) === 'eye-level' ? inside.map(function (n) { return entry(n, 410000); }) : []};
    }),
    session_file_pull: theirs(function (args) {
      var path = window.fromSam[way(args.at)];
      return path ? {got: 9, size: 9, path: path} : Promise.reject('That session sent no such file.');
    }),
    session_picture: theirs(function (args) { return pictures[args.path] || Promise.reject('That session sent no such file.'); })
  });
})();

(async function () {
  const choose = (row) => ['mousedown', 'mouseup'].forEach((e) => row.dispatchEvent(new MouseEvent(e, { bubbles: true, button: 0 })));
  const rowOf = (title) => all('.ca-lane.is-agent').find((r) => r.textContent.includes(title));
  const loaded = (img) => img.complete && img.naturalWidth > 0;
  // The panel of the session asked about, not the one it takes the place of.
  const SAMS = '[data-shows-session="team:Kestrel:laptop:s"] ';
  const MAYAS = '[data-shows-session="team:Northwind:maya:s"] ';
  await waitFor('.ca-session-people');
  all('.ca-session-people button').find((b) => b.textContent === 'All').click();
  choose(await waitFor(() => rowOf('Review account setup')));
  const chip = await waitFor(SAMS + '.ca-fileschip');
  check('the header counts what its agent handed over', chip.textContent.includes('3 files, 1 folder'), chip.textContent);
  await waitFor(() => all(SAMS + '.ca-md-img img').length === 2 && all(SAMS + '.ca-md-img img').every(loaded), null, 'the pictures its prompt and reply show');
  const asks = window.teamFileAsks.filter((a) => a.n !== undefined);
  check('each is asked for by where it is', JSON.stringify(asks.map((a) => [a.cursor, a.n, a.path])) === JSON.stringify([[100, 0, 'images/0123456789abcdef.png'], [300, 0, '/Users/sam/projects/mobile/after.png']]), JSON.stringify(asks));
  await waitFor(() => all(SAMS + '.ca-present-shot img').length === 2 && all(SAMS + '.ca-present-shot img').every(loaded), null, 'the pictures handed over');
  check('what was handed over is a card, by name', q(SAMS + '.ca-present-caption').textContent.includes('finished views') && all(SAMS + '.ca-present .ca-midcut').map((n) => n.textContent).join().includes('studio.jpg') && q(SAMS + '.ca-foldercard-name').textContent === 'eye-level/');
  const looked = window.teamFileAsks.flatMap((a) => (a.files ? a.files.map((f) => f.path) : []));
  check('no other file it names is asked for', !looked.some((p) => /\.env|account\.tsx/.test(p)) && !q(SAMS + '.ca-thread-agent button.ca-ic-path'), looked.join());

  chip.click();
  await waitFor('.ca-fileview');
  check('the preview says whose it is', q('.ca-fileview .ca-devbadge').textContent === 'Sam');
  all('.ca-fileview-pick').find((r) => r.textContent.startsWith('eye-level')).click();
  await waitFor(() => all('.ca-fileview-tile img').length === 2 && all('.ca-fileview-tile img').every(loaded), null, 'the folder’s pictures');
  all('.ca-fileview-pick').find((r) => r.textContent.startsWith('README')).click();
  await waitFor(() => q('.ca-fileview-doc'), null, 'the document');
  check('a copy is what opens or is saved', !!q('.ca-fileview-tools [aria-label="Open locally"]') && !q('.ca-fileview-tools [aria-label="Reveal in Finder"]'));
  q('.ca-fileview-tools [aria-label=Close]').click();

  // Asked of hers alone: Sam's README, still being drawn as its preview closes, asks for its picture.
  const hers = () => window.teamFileAsks.filter((a) => a.key === 'team:Northwind:maya:s');
  choose(rowOf('Verify invoice totals'));
  await waitFor(MAYAS.trim());
  await waitFor(() => hers().length > 0);
  await wait(300);
  check('one shared without its files is asked once, and has none', !q(MAYAS + '.ca-fileschip') && hers().length === 1 && hers().every((a) => a.n === undefined && !a.files && !a.at), JSON.stringify(hers()));
  done();
})().catch(stopped);
