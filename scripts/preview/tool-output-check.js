// Checks clipped tool outputs in a session's conversation: expanding a clipped call shows its
// head + tail preview immediately while loading the full output on demand (`session_tool_output`),
// swaps in the full output with its size and an Expand height toggle, and caches it across
// collapse/re-expand; a failed load keeps the preview and offers Retry.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/tool-output-check.js
// As PREVIEW_INIT (with PREVIEW_NAME=tool-output-light / tool-output-dark) it leaves the panel
// open with one loaded full output and one error/retry preview expanded for screenshots.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var picked = null;
  var loadCalls = [];
  var failFirst = true;
  var CLIPPED_PREVIEW = [
    '{',
    '  "truncated": true,',
    '  "next_offset": 39038,',
    '  "meeting_title": "Sound Place Love Demo",',
    '  "transcript": "[09:14:02] Microphone: Welcome everyone, let’s walk through the iPhone screen layout…',
    '…',
    '[09:42:02] System audio: Then they just put it in their pocket.\\n\\n[09:42:08] Microphone: I agree."',
    '}',
  ].join('\n');
  var FULL_TRANSCRIPT = [
    '{',
    '  "truncated": true,',
    '  "next_offset": 39038,',
    '  "meeting_title": "Sound Place Love Demo",',
    '  "participants": ["Gordon", "Nick", "Maya"],',
    '  "transcript": "[09:14:02] Microphone: Welcome everyone, let’s walk through the iPhone screen layout.',
    '[09:18:45] System audio: The ready screen didn’t stretch all the way to the bottom on Safari.',
    '[09:24:10] System audio: Can we add a Quiet your phone checklist with a live count on the console?',
    '[09:31:22] Microphone: Yes, and a dim connected line on the room screen while the piece plays.',
    '[09:38:15] System audio: Once playback starts, people just lock their screen and put it away.',
    '[09:42:02] System audio: Then they just put it in their pocket.',
    '[09:42:08] Microphone: I agree."',
    '}',
  ].join('\n') + '\n' + '// ' + 'transcript detail '.repeat(240);
  var ERR_PREVIEW = '{\n  "truncated": false,\n  "transcript": "[09:42:10] System audio: Let’s review the second half…\n…\n[09:58:08] Microphone: Yep."\n}';
  var ERR_FULL = '{\n  "truncated": false,\n  "transcript": "[09:42:10] System audio: Let’s review the second half.\\n[09:58:08] Microphone: Yep."\n}';

  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_page' && picked && (args || {}).key === picked.key) {
      var at = Date.now() - 8 * 60e3;
      var item = function (kind, text, cursor, extra) {
        return Object.assign({ at: at + cursor * 1000, kind: kind, text: text, failed: false, cursor: cursor, n: 0 }, extra || {});
      };
      return Promise.resolve({
        before: null,
        after: 20,
        items: [
          item('you', 'Can you look at the granola transcript of the meeting we just had and come up with a plan for all of their feedback?', 0),
          item('tool', 'claude_ai_Granola · get_meeting_transcript', 1, {
            id: 't1',
            input: JSON.stringify({ include_timestamps: true, meeting_id: 'not_fszo0cjwzgwphl' }, null, 2),
          }),
          item('result', '', 2, { id: 't1', output: CLIPPED_PREVIEW, outputClipped: true }),
          item('tool', 'claude_ai_Granola · get_meeting_transcript', 3, {
            id: 't2',
            input: JSON.stringify({ include_timestamps: true, meeting_id: 'not_fszo0cjwzgwphl', offset: 39038 }, null, 2),
          }),
          item('result', '', 4, { id: 't2', output: ERR_PREVIEW, outputClipped: true }),
          item('agent', 'I read the full transcript and drafted a plan covering the Safari viewport stretch, the Quiet your phone checklist, and the room screen status line.', 5),
        ],
      });
    }
    if (cmd === 'session_tool_output' && picked && (args || {}).key === picked.key) {
      var cursor = (args || {}).cursor;
      var n = (args || {}).n;
      loadCalls.push(cursor + ':' + n);
      window.__calls.push([cmd, args, options]);
      if (cursor === 2) {
        return Promise.resolve({ output: FULL_TRANSCRIPT, clipped: false });
      }
      if (cursor === 4) {
        if (failFirst) {
          failFirst = false;
          return Promise.reject('Mac Studio is offline.');
        }
        return Promise.resolve({ output: ERR_FULL, clipped: false });
      }
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.tools = 'detailed';
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (!picked && !l.hidden && !s.visitor && !s.archived) picked = { key: s.key, lane: l.id };
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var panel = function (sel) { return Array.prototype.slice.call(document.querySelectorAll('.ca-sessinsp ' + sel)); };

  // In PREVIEW_INIT screenshot mode, `check` / `done` aren't injected; expand both calls so the
  // screenshot shows both a loaded full output and a kept preview with Retry.
  var isCheck = typeof check === 'function';
  var waitForEl = function (fn, ms) {
    if (typeof until === 'function') return until(fn, ms);
    return new Promise(function (resolve, reject) {
      var deadline = Date.now() + ms;
      (function tick() {
        var hit = fn();
        if (hit) return resolve(hit);
        if (Date.now() > deadline) return reject(new Error('timed out'));
        setTimeout(tick, 50);
      })();
    });
  };

  if (isCheck) say('tool output check: waiting for the list');
  waitForEl(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return waitForEl(function () { return panel('.ca-thread-toolhead').length >= 1; }, 10000);
    })
    .then(function () {
      // Open folded run if present so both Granola tool calls are visible.
      var runHead = panel('.ca-thread-runhead')[0];
      if (runHead) runHead.click();
      return waitForEl(function () { return panel('.ca-thread-toolhead').length >= 2; }, 5000);
    })
    .then(function () {
      if (isCheck) check('nothing fetched while collapsed', loadCalls.length === 0, loadCalls.join(','));
      var heads = panel('.ca-thread-toolhead');
      heads[0].click();
      return waitForEl(function () {
        var meta = panel('.ca-thread-outmeta')[0];
        return meta && meta.textContent.indexOf('Full output') >= 0;
      }, 5000);
    })
    .then(function () {
      var out0 = panel('.ca-thread-out')[0];
      var meta0 = panel('.ca-thread-outmeta')[0];
      if (isCheck) {
        check('first call fetched full output on expand', loadCalls.indexOf('2:0') >= 0, loadCalls.join(','));
        check('first call displays full transcript text', out0 && out0.textContent.indexOf('Quiet your phone checklist') >= 0);
        check('first call shows size and Expand height', meta0 && meta0.textContent.indexOf('Full output') >= 0 && meta0.textContent.indexOf('Expand height') >= 0, meta0 && meta0.textContent);
      }
      // Expand the second call (fails first, keeps head+tail preview and offers Retry).
      panel('.ca-thread-toolhead')[1].click();
      return waitForEl(function () {
        var metas = panel('.ca-thread-outmeta');
        return metas.length >= 2 && metas[1].textContent.indexOf('Retry') >= 0;
      }, 5000);
    })
    .then(function () {
      if (!isCheck) return;
      var outs = panel('.ca-thread-out');
      var metas = panel('.ca-thread-outmeta');
      check('failed load keeps head + tail preview', outs[1] && outs[1].textContent.indexOf('truncated') >= 0 && outs[1].textContent.indexOf('Yep.') >= 0);
      check('failed load shows error and Retry', metas[1] && metas[1].textContent.indexOf('Mac Studio is offline') >= 0 && metas[1].textContent.indexOf('Retry') >= 0, metas[1] && metas[1].textContent);

      // Toggle Expand height on the first output.
      var toggle = metas[0].querySelector('.ca-thread-outbtn');
      toggle.click();
      return waitForEl(function () {
        var o = panel('.ca-thread-out')[0];
        var t = panel('.ca-thread-outmeta')[0].querySelector('.ca-thread-outbtn');
        return o && o.classList.contains('is-tall') && t && t.textContent === 'Shorter';
      }, 3000).then(function () {
        check('Expand height sets .is-tall', true);
        panel('.ca-thread-outmeta')[0].querySelector('.ca-thread-outbtn').click();
        return waitForEl(function () {
          var o = panel('.ca-thread-out')[0];
          var t = panel('.ca-thread-outmeta')[0].querySelector('.ca-thread-outbtn');
          return o && !o.classList.contains('is-tall') && t && t.textContent === 'Expand height';
        }, 3000);
      }).then(function () {
        check('Shorter clears .is-tall', true);
        // Retry the second output and confirm it resolves.
        var retry = panel('.ca-thread-outmeta')[1].querySelector('.ca-thread-outbtn');
        retry.click();
        return waitForEl(function () {
          var m = panel('.ca-thread-outmeta')[1];
          return m && m.textContent.indexOf('Full output') >= 0;
        }, 5000);
      }).then(function () {
        check('Retry loads the full output', panel('.ca-thread-out')[1].textContent.indexOf('Let’s review the second half.') >= 0);
        // Collapse and re-expand the first call: should use cache without a second fetch.
        var beforeCount = loadCalls.filter(function (c) { return c === '2:0'; }).length;
        var head0 = panel('.ca-thread-toolhead')[0];
        head0.click();
        return waitForEl(function () { return panel('.ca-thread-out').length === 1; }, 3000).then(function () {
          head0.click();
          return waitForEl(function () { return panel('.ca-thread-out').length === 2; }, 3000).then(function () {
            var afterCount = loadCalls.filter(function (c) { return c === '2:0'; }).length;
            check('re-expanding uses cache without refetching', beforeCount === 1 && afterCount === 1, beforeCount + ' -> ' + afterCount);
            done();
          });
        });
      });
    })
    .catch(function (e) {
      if (isCheck) stopped(e);
    });
})();
