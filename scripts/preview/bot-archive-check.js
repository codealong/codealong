// Archive from a face, reveal in View, and restore only from the read-only conversation.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-archive-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  var faces = function () { return all('.ca-sidebot'); };
  var row = function () { return q('.ca-archived-bot'); };
  var ops = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'archive'; }); };
  // The engine publishes a new board after the current turn finishes.
  var publish = async function (archived) {
    var board = await window.__TAURI_INTERNALS__.invoke('get_board');
    var bot = board.bots.find(function (b) { return b.id === 'b-sec'; });
    if (archived) {
      bot.archivedAt = Date.now() - 3600000;
      bot.kept = bot.session;
      delete bot.session;
      board.lanes.forEach(function (l) { l.sessions = l.sessions.filter(function (s) { return s.key !== bot.kept; }); });
    }
    window.__emit('board', board);
  };
  async function run() {
    await until(function () { return faces().length === 2; }, 20000, 'the two bots');
    rightClick(faces()[0]);
    await wait(100);
    check('a bot without a session has Archive bot…', menuLabels().includes('Archive bot…'), menuLabels().join(' | '));
    menuItem('Archive bot…')();
    await until(function () { return q('.ca-botarchive'); }, 3000, 'the archive dialog');
    all('.ca-botarchive button').find(function (b) { return b.textContent === 'Cancel'; }).click();
    await until(function () { return !q('.ca-botarchive'); }, 3000, 'cancelled');
    check('cancel leaves it alone', ops().length === 0);
    rightClick(faces()[1]);
    await wait(100);
    menuItem('Archive bot…')();
    var dlg = await until(function () { return q('.ca-botarchive'); }, 3000, 'confirmation for a working bot');
    check('it can finish its turn and says how to find it', /Archive after this turn/.test(dlg.textContent) && /Show archived bots/.test(dlg.textContent), dlg.textContent);
    check('the reminder aligns with the message', q('.ca-dialog-body p', dlg).getBoundingClientRect().left === q('.ca-dialog-lede', dlg).getBoundingClientRect().left);
    q('button[type="submit"]', dlg).click();
    await until(function () { return ops().length === 1; }, 3000, 'archive requested');
    check('archives the bot itself', ops()[0].id === 'b-sec' && ops()[0].archived === true);
    await publish(true);
    await until(function () { return faces().length === 1; }, 5000, 'only the idle face remains');
    check('hidden by default, with no archive button or count under Bots', !row() && !/archived/i.test(q('.ca-orchestrators').textContent));
    q('.ca-viewmenu-btn').click();
    var toggle = await until(function () { return q('.ca-show-archived-bots input'); }, 3000, 'the checkbox in View');
    check('the last filter is off by default', !toggle.checked && q('.ca-viewmenu-filters').lastElementChild.contains(toggle));
    toggle.click();
    await until(row, 5000, 'the archived row');
    q('.ca-viewmenu-btn').click();
    check('shown separately from idle, without a restore button or row in the sidebar', /Archived/.test(row().textContent) && !q('button', row()) && faces().length === 1 && !q('[id$="::bot:b-rel"]'));
    var chip = q('.ca-chip', row()).getBoundingClientRect();
    var lane = q('.ca-chips', row()).getBoundingClientRect();
    check('the badge stays visible beside a long status', chip.right <= lane.right + 1 && chip.top >= lane.top && chip.bottom <= lane.bottom + 1 && chip.left >= lane.left - 1);
    row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    var restore = await until(function () { return q('.ca-botinsp .ca-panelhead') && actionIn(q('.ca-botinsp .ca-panelhead'), 'Restore'); }, 5000, 'Restore in the head over its conversation');
    await until(function () { return q('.ca-botinsp .ca-botconv-quiet'); }, 5000, 'saved conversation');
    check('read-only', !q('.ca-botinsp textarea, .ca-botinsp [contenteditable="true"]'));
    restore.click();
    await until(function () { return ops().length === 2; }, 3000, 'restore requested');
    check('restores the same bot', ops()[1].id === 'b-sec' && ops()[1].archived === false);
    await publish(false);
    await until(function () { return faces().length === 2 && !row(); }, 5000, 'back in the sidebar');
  }
  run().then(done).catch(stopped);
})();
