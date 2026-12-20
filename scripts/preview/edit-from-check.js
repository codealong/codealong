// A session and each end of a message fork in Codealong. The first prompt needs
// a dialog because there would be no history to show. Only its Send sends a prompt.
// Stand in for the copy with another session so the box can show the draft.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/edit-from-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var xhr = new XMLHttpRequest();
  xhr.open('GET', './board.json', false);
  xhr.send();
  var board = JSON.parse(xhr.responseText);
  var picked = null;
  board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (!picked && !s.archived && !l.hidden && s.harness === 'claude') picked = s; }); });
  if (!picked) { stopped('no Claude Code session to show'); return; }
  var sessionKey = picked.key;
  var copy;
  board.lanes.forEach(function (l) { l.sessions.forEach(function (s) {
    if (!copy && !s.archived && !l.hidden && s.harness === 'claude' && s.key !== sessionKey && s.status !== 'needs' && !s.helper) copy = s;
  }); });
  if (!copy) { stopped('no second session for the copy'); return; }
  var at = picked.lastActivity || Date.now();
  var said = function (kind, text, cursor) { return { at: at - (500 - cursor) * 1000, kind: kind, text: text, failed: false, cursor: cursor, n: 0 }; };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args) {
    if (cmd === 'session_page' && args && args.key === sessionKey) {
      return Promise.resolve({ before: null, after: 500, items: [said('you', 'Now test it\nwith the old fixtures too\n\n![image](images/0123456789abcdef.png)', 100), said('agent', 'Fixed: it reads nested lists now.', 200), said('you', 'Check the parser\n\n![image](images/0123456789abcdef.png)', 300), said('agent', 'All 40 pass.', 400)] });
    }
    if (cmd === 'fork_conversation') {
      window.__calls.push([cmd, args]);
      return Promise.resolve({ key: args.point.kind === 'before' ? copy.key : 'claude:atlas:fresh', message: null });
    }
    return real.apply(this, arguments);
  };
  var prompts = function () { return all('.ca-thread-said.is-you'); };
  var dialog = function () { return q('.ca-editdlg'); };
  var box = function () { return q('.ca-editdlg textarea'); };
  var send = function () { return q('.ca-editdlg button[type="submit"]'); };

  (async function () {
    try {
      say('fork from here check: opening a conversation');
      await until(function () { return q('[id$="::' + sessionKey + '"]'); }, 20000, 'the session isn’t listed');
      q('[id$="::' + sessionKey + '"]').dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      await until(function () { return prompts().length === 2; }, 20000, 'no conversation of two prompts');
      var first = await menuOf(prompts()[0]);
      check('the first prompt offers a draft dialog', first.indexOf('Fork from here…') >= 0, first.join(' | '));
      menuItem('Fork from here…')();
      await until(dialog, 3000, 'no dialog');
      check('it opens a dialog to edit it in', q('.ca-editdlg h2').textContent === 'Fork from here');
      check('it explains when the session starts', /Sending starts a new conversation/.test(q('.ca-editdlg .ca-dialog-lede').textContent));
      check('holding the prompt as you wrote it', box().value === 'Now test it\nwith the old fixtures too', JSON.stringify(box().value));
      check('with its image in a strip under its words', all('.ca-editdlg .ca-imgthumb').length === 1);
      check('with the cursor in it, at the end', document.activeElement === box() && box().selectionStart === box().value.length, document.activeElement && document.activeElement.tagName);
      type(box(), 'Now lint it');
      await wait(50);
      key(box(), { key: 'Enter', metaKey: true });
      await until(function () { return calls('fork_conversation').length === 1; }, 3000, 'no fork asked for');
      var asked = calls('fork_conversation')[0][1];
      check('⌘⏎ forks from before that prompt with the edit', asked.key === sessionKey && asked.point.kind === 'first' && asked.point.cursor === 100 && asked.prompt.indexOf('Now lint it') === 0, JSON.stringify(asked));
      check('and the image goes with it', asked.prompt === 'Now lint it\n\n![image](images/0123456789abcdef.png)', JSON.stringify(asked.prompt));
      await until(function () { return !dialog(); }, 3000, 'the dialog stayed');
      check('and closes the dialog', true);
      await menuOf(prompts()[0]);
      menuItem('Fork from here…')();
      await until(dialog, 3000, 'no dialog the second time');
      type(box(), '  ');
      await wait(50);
      check('the image alone can be sent', !send().disabled);
      q('.ca-editdlg .ca-imgthumb-x').click();
      await wait(50);
      check('but with the image taken out too, nothing can', send().disabled && all('.ca-editdlg .ca-imgthumb').length === 0);
      key(box(), { key: 'Enter', metaKey: true });
      await wait(50);
      check('nor by ⌘⏎', calls('fork_conversation').length === 1 && !!dialog());
      key(document.activeElement, { key: 'Escape' });
      await until(function () { return !dialog(); }, 3000, 'Escape left the dialog up');
      check('Escape closes it without a fork', calls('fork_conversation').length === 1);
      await menuOf(q('[id$="::' + sessionKey + '"]'));
      menuItem('Fork')();
      await until(function () { return calls('fork_conversation').length === 2; }, 3000, 'no session fork');
      var latest = calls('fork_conversation')[1][1];
      check('Fork copies the latest conversation in the app', latest.key === sessionKey && latest.point.kind === 'latest' && !latest.prompt, JSON.stringify(latest));
      await menuOf(q('.ca-thread-said.is-agent'));
      menuItem('Fork from here')();
      await until(function () { return calls('fork_conversation').length === 3; }, 3000, 'no reply fork');
      var reply = calls('fork_conversation')[2][1];
      check('a reply stays in the copy with no prompt', reply.key === sessionKey && reply.point.kind === 'through' && reply.point.cursor === 200 && !reply.prompt, JSON.stringify(reply));
      var second = await menuOf(prompts()[1]);
      check('a later prompt has Fork from here after Copy message', second.indexOf('Copy message') === 0 && second.indexOf('Fork from here') > 0, second.join(' | '));
      menuItem('Fork from here')();
      await until(function () { return calls('fork_conversation').length === 4; }, 3000, 'no prompt fork');
      var before = calls('fork_conversation')[3][1];
      check('a prompt cuts before the message and sends nothing', before.key === sessionKey && before.point.kind === 'before' && before.point.cursor === 300 && !before.prompt, JSON.stringify(before));
      var draft = await until(function () {
        var el = q('.ca-sessinsp .ca-composer textarea');
        return el && el.value === 'Check the parser' && el;
      }, 6000, 'the new session did not show the editable prompt');
      check('the draft has focus and keeps the image', document.activeElement === draft && !!q('.ca-sessinsp .ca-composer .ca-imgthumb'));
    } catch (e) {
      return stopped(e);
    }
    done();
  })();
})();
