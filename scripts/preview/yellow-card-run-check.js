// Checks Run on shell code blocks inside yellow ask and question cards (BotAskOver and
// SessionApproval): fenced shell blocks get a Play (Run) button before Copy, clicking it calls
// `run_command` for the session in its folder, non-shell blocks and pending Bash tool-call inputs
// keep Copy alone, and both buttons stay inside the card with clean contrast in light and dark.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/yellow-card-run-check.js
// @fixture-run: PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/yellow-card-run-check.js
(function () {
  window.__BOTS__ = { asking: true };
  localStorage.setItem('codealong.project', 'All projects');
  var botCmd = '/opt/homebrew/bin/corepack enable && yarn --version';
  var askCmd = 'npm test -- --run';
  var botKey = 'claude:claude:api-openapi';
  var botFolder = null;
  var other = null;
  var toolSession = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'run_command') {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve('Running in Codealong’s terminal. What it prints goes to the session when it ends.');
    }
    if (cmd === 'session_pending' && other && args && args.key === other.key) {
      return Promise.resolve({
        id: 'ask-shell-q',
        label: 'Asks you · Run the check?',
        input: '',
        questions: [
          {
            question: 'Please run this in your terminal:\n\n```zsh\n' + askCmd + '\n```',
            header: 'Verify',
            options: [{ label: 'It passed' }, { label: 'It failed' }],
          },
        ],
      });
    }
    if (cmd === 'session_pending' && toolSession && args && args.key === toolSession.key) {
      return Promise.resolve({ id: 'tool-bash', label: 'Bash', input: 'rm -rf dist' });
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      (board.bots || []).forEach(function (b) {
        if (b.id === 'b-sec' && b.asks && b.asks.length > 0) {
          b.asks[0].questions[0].question =
            'Please run this in your terminal:\n\n```bash\n' + botCmd + '\n```\n\nExpected version output:\n\n```json\n{"yarn":"4.18.0"}\n```';
        }
      });
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.key === botKey && !s.visitor) {
            var inside = s.cwd === l.path || (s.cwd && s.cwd.indexOf(l.path.replace(/\/$/, '') + '/') === 0);
            botFolder = s.cwd && inside ? s.cwd : l.path;
            return;
          }
          if (l.hidden || l.device || s.visitor || s.archived || s.bot) return;
          if (!other) {
            s.status = 'needs';
            s.statusSince = Date.now() - 60e3;
            s.asks = false;
            s.hosted = false;
            s.excerpt = 'Asks you · Run the check?';
            var insideOther = s.cwd === l.path || (s.cwd && s.cwd.indexOf(l.path.replace(/\/$/, '') + '/') === 0);
            other = { key: s.key, lane: l.id, folder: s.cwd && insideOther ? s.cwd : l.path };
            return;
          }
          if (!toolSession) {
            s.status = 'needs';
            s.statusSince = Date.now() - 30e3;
            s.asks = false;
            s.hosted = false;
            s.excerpt = 'Wants to run · rm -rf dist';
            toolSession = { key: s.key, lane: l.id };
          }
        });
      });
      return board;
    });
  };

  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var runCalls = function () { return window.__calls.filter(function (c) { return c[0] === 'run_command'; }); };
  var runBtnOf = function (b) { return b.querySelector('.ca-codeblock-tools button[aria-label^="Run "]'); };

  say('yellow-card-run check: waiting for bot row');
  until(function () { return q('.ca-orchestrators [id$="::' + botKey + '"]'); }, 20000, 'the bot’s row')
    .then(function (row) {
      press(row);
      return until(function () { return all('.ca-botask-tray .ca-codeblock').length === 2; }, 5000, 'bot ask code blocks');
    })
    .then(function () {
      var tray = q('.ca-botask-tray');
      var blocks = all('.ca-codeblock', tray);
      var shell = blocks[0];
      var json = blocks[1];
      var runBtn = runBtnOf(shell);
      var tools = all('.ca-codeblock-tools button', shell);
      check('shell block in bot yellow card has Run before Copy', tools.length === 2 && tools[0] === runBtn && tools[1].getAttribute('aria-label') === 'Copy', tools.map(function (b) { return b.getAttribute('aria-label'); }).join(', '));
      check('non-shell block in bot yellow card keeps Copy alone', !runBtnOf(json) && all('.ca-codeblock-tools button', json).length === 1);
      var sr = shell.getBoundingClientRect();
      var tr = shell.querySelector('.ca-codeblock-tools').getBoundingClientRect();
      check('Run and Copy buttons sit inside the code block bounds', tr.left >= sr.left && tr.right <= sr.right + 1 && tr.top >= sr.top && tr.bottom <= sr.bottom + 1, JSON.stringify({ sr: [sr.left, sr.right, sr.top, sr.bottom], tr: [tr.left, tr.right, tr.top, tr.bottom] }));
      runBtn.click();
      return until(function () { return runCalls().length === 1; }, 3000, 'run_command from bot ask');
    })
    .then(function () {
      var args = runCalls()[0][1];
      check('Run in bot yellow card sends run_command for its session and folder', args.key === botKey && args.folder === botFolder && args.text === botCmd && args.block === true, JSON.stringify(args));
      var otherRow = document.getElementById('row-' + other.lane + '::' + other.key);
      check('found a regular session row with a pending question', !!otherRow);
      press(otherRow);
      return until(function () { return q('.ca-composer.is-questions:not(.ca-botask-tray) .ca-codeblock'); }, 5000, 'session question yellow card code block');
    })
    .then(function (block) {
      var runBtn = runBtnOf(block);
      check('shell block in session question yellow card has Run', !!runBtn);
      runBtn.click();
      return until(function () { return runCalls().length === 2; }, 3000, 'run_command from session question');
    })
    .then(function () {
      var args = runCalls()[1][1];
      check('Run in session question yellow card sends run_command for its session and folder', args.key === other.key && args.folder === other.folder && args.text === askCmd && args.block === true, JSON.stringify(args));
      var toolRow = document.getElementById('row-' + toolSession.lane + '::' + toolSession.key);
      check('found a session row with a pending Bash approval', !!toolRow);
      press(toolRow);
      return until(function () { return q('.ca-composer.is-approval .ca-approval-input'); }, 5000, 'Bash approval card');
    })
    .then(function (pre) {
      var block = pre.closest('.ca-codeblock');
      check('pending Bash tool approval keeps Copy alone (no Run)', !runBtnOf(block) && all('.ca-codeblock-tools button', block).length === 1);
    })
    .then(done)
    .catch(stopped);
})();
