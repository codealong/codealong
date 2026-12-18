// Checks the quick panel keeping its repo as you move the start to another machine (machineLoad.ts
// `repoOnMachine`), opened to improve Codealong, which starts in no repo but the one it was on:
// ⌘D to the Mac mini, which has copies of this machine's worktrees, keeps the repo, and so does
// coming back. The box has the keyboard after each move, and a picture pasted into it is attached.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh quick '' scripts/preview/quick-machine-repo-check.js
(function () {
  var MINI = '9f8e7d6c5b';
  // This runs before the app's script: the mini has a copy of every worktree here.
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'devices') return p;
    return Promise.all([p, real('get_board')]).then(function (both) {
      var view = both[0];
      var mini = view.devices.filter(function (d) { return d.short === MINI; })[0];
      if (!mini) return view;
      mini.online = true;
      mini.remoteControl = true;
      var have = {};
      view.lanes.forEach(function (l) { have[l.id] = true; });
      both[1].lanes.forEach(function (l) {
        if (l.hidden || l.device || have['@' + MINI + ':' + l.id]) return;
        var copy = JSON.parse(JSON.stringify(l));
        copy.id = '@' + MINI + ':' + l.id;
        copy.device = { name: mini.name, short: MINI, color: mini.color, online: true, lastSeen: null };
        copy.sessions = [];
        copy.targets = [];
        copy.defaultTarget = null;
        view.lanes.push(copy);
      });
      return view;
    });
  };

  var SHOTS = [{ kind: 'image', name: 'Main window', path: 'images/0000000000000000000000000000000000000000000000000000000000000001.png' }];
  var input = function () { return q('.ca-quick-input textarea'); };
  var thumbs = function () { return all('.ca-quick-attached .ca-imgthumb'); };
  var chip = function (title) { return all('.ca-quick-bar .ca-quick-chip').filter(function (c) { return (c.title || '').indexOf(title) >= 0; })[0]; };
  var machine = function () { var c = chip('Machine'); return c ? c.textContent.trim() : ''; };
  var repo = function () { var c = chip('Repo'); return c ? c.textContent.trim() : ''; };
  var linux = window.__CODEALONG_PLATFORM__ === 'linux' || /\bLinux\b/.test(navigator.userAgent);
  var toMachine = async function (named) {
    key(input(), { key: 'd', code: 'KeyD', metaKey: !linux, ctrlKey: linux });
    await until(function () { return all('.ca-picker .ca-picker-opt').length > 0; }, 3000, 'the machine menu');
    var opt = all('.ca-picker .ca-picker-opt').filter(function (o) { return named.test(o.textContent); })[0];
    if (!opt) throw new Error('no ' + named + ' in the machine menu: ' + all('.ca-picker .ca-picker-opt').map(function (o) { return o.textContent; }).join(' | '));
    opt.click();
    await until(function () { return !q('.ca-picker') && named.test(machine()); }, 3000, 'the machine menu closing on ' + named);
    // The box gets the keyboard back a frame after the menu closes; the checks say if it doesn't.
    await until(function () { return document.activeElement === input(); }, 2000).catch(function () {});
  };
  // A picture pasted as a screenshot comes: a file on the clipboard and no text.
  var pastePicture = function () {
    var data = new DataTransfer();
    data.items.add(new File([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])], 'image.png', { type: 'image/png' }));
    var target = document.activeElement || document.body;
    target.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  };

  (async function () {
    try {
      await until(function () { return window.__quickOpen && input() && calls('devices').length > 0 && !!chip('Machine'); }, 20000, 'the panel and its machine menu (run with PREVIEW_DEVICES)');
      var board = await window.__TAURI_INTERNALS__.invoke('get_board');
      var lane = board.lanes.filter(function (l) { return !l.hidden && !l.startsChats && !l.device && l.project; })[0];
      if (!lane) throw new Error('no worktree in a project on the board');
      window.__quickOpen({ improve: { shots: SHOTS } }, Object.assign({}, board, { improve: { project: lane.project, laneId: lane.id } }));
      await until(function () { return thumbs().length === 1 && repo() === lane.repo; }, 5000, 'the panel on Codealong’s worktree, with its picture');

      await toMachine(/Mac mini/);
      check('⌘D moves the start to the mini', /Mac mini/.test(machine()), machine());
      check('in the repo it was in here', repo() === lane.repo, repo() + ' (was ' + lane.repo + ')');
      check('the box has the keyboard', document.activeElement === input(), document.activeElement && document.activeElement.outerHTML.slice(0, 120));
      var saves = calls('save_attachment').length;
      pastePicture();
      await until(function () { return calls('save_attachment').length > saves && thumbs().length === 2; }, 3000).catch(function () {});
      check('a picture pasted there is attached', thumbs().length === 2, thumbs().length + ' pictures, ' + (calls('save_attachment').length - saves) + ' kept');

      await toMachine(/This machine/);
      check('back on this machine', !/Mac mini/.test(machine()), machine());
      check('still in the repo', repo() === lane.repo, repo() + ' (was ' + lane.repo + ')');
      check('the box has the keyboard again', document.activeElement === input(), document.activeElement && document.activeElement.outerHTML.slice(0, 120));
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
