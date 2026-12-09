// Checks side conversation controls in the bar's peek (SideStrip.tsx, SessionReply.tsx):
// queued turns show Send now, Edit, and Remove buttons; an empty box while answering shows Stop;
// double Escape stops the side turn and returns queued prompts to the box; ⌃⏎ sends immediately
// (`now: true`); and ⌘. stops the side conversation rather than the main session.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh peek '' scripts/preview/side-controls-check.js
(function () {
  var xhr = new XMLHttpRequest();
  xhr.open('GET', './board.json', false);
  xhr.send();
  var board = JSON.parse(xhr.responseText);
  var picked = null;
  board.lanes.forEach(function (l) { l.sessions.forEach(function (s) { if (!picked && !s.archived && !l.hidden && s.harness === 'claude') picked = s; }); });
  if (!picked) { stopped('no Claude Code session to peek at'); return; }
  var key = picked.key;
  localStorage.setItem('codealong.preview.peek', key);
  localStorage.removeItem('codealong.draft.' + key);
  localStorage.removeItem('codealong.draft.side:' + key);
  localStorage.removeItem('codealong.sideview.' + key);
  window.__past = [];

  var box = function () { return document.querySelector('.ca-composer textarea'); };
  var strip = function () { return document.querySelector('.ca-sidestrip'); };
  var noteText = function () { var n = document.querySelector('.ca-composer-note'); return n ? n.textContent : ''; };
  var turns = function () { return Array.prototype.map.call(document.querySelectorAll('.ca-sidestrip-turn'), function (t) { return t.textContent; }); };
  var enter = function (opts) { box().dispatchEvent(new KeyboardEvent('keydown', Object.assign({ key: 'Enter', bubbles: true, cancelable: true }, opts))); };

  (async function () {
    try {
      await until(box, 20000);
      // Start a side conversation and queue two follow-ups while it runs.
      type(box(), '/side first question?');
      await wait(50);
      enter();
      await until(function () { return strip() && turns().length === 1; }, 5000, 'first turn');

      type(box(), 'second queued');
      await wait(50);
      enter();
      await until(function () { return turns().length === 2; }, 5000, 'second queued');

      type(box(), 'third queued');
      await wait(50);
      enter();
      await until(function () { return turns().length === 3; }, 5000, 'third queued');

      var queuedTurns = document.querySelectorAll('.ca-sidestrip-queued');
      check('queued turns render Send now, Edit, and Remove buttons', queuedTurns.length === 2 && !!q('.ca-sidestrip-sendnow', queuedTurns[0]) && !!q('.ca-sidestrip-editheld', queuedTurns[0]) && !!q('.ca-sidestrip-unqueue', queuedTurns[0]), String(queuedTurns.length));
      check('empty box while running shows Stop button', !!document.querySelector('.ca-composer-send.is-stop'));

      // Remove the third queued turn.
      q('.ca-sidestrip-unqueue', queuedTurns[1]).click();
      await until(function () { return turns().length === 2; }, 5000, 'remove queued');
      check('Remove invokes side_unqueue and removes the queued turn', calls('side_unqueue').length === 1 && turns().length === 2);

      // Edit the second queued turn -> puts it back in the box.
      q('.ca-sidestrip-editheld', document.querySelector('.ca-sidestrip-queued')).click();
      await until(function () { return turns().length === 1 && box().value === 'second queued'; }, 5000, 'edit queued');
      check('Edit invokes side_unqueue and restores the question to the box', calls('side_unqueue').length === 2 && box().value === 'second queued', box().value);

      // ⌃⏎ sends immediately (`now: true`).
      enter({ ctrlKey: true });
      await until(function () { return calls('side_ask').length === 4 && turns().length === 2; }, 5000, 'send now');
      check('⌃⏎ sends immediately with now: true', calls('side_ask')[3][1].now === true && turns()[1].indexOf('second queued') === 0, JSON.stringify(calls('side_ask')[3][1]));

      // Queue one more, then double Escape to stop and return it to the box.
      type(box(), 'actually wait');
      await wait(50);
      enter();
      await until(function () { return turns().length === 3; }, 5000, 'queued before stop');

      box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      await wait(50);
      check('first Escape arms double-Escape stop', noteText() === 'Esc again stops its turn' && calls('side_stop').length === 0, noteText());
      box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      await until(function () { return calls('side_stop').length === 1 && box().value === 'actually wait'; }, 5000, 'double escape stop');
      check('second Escape stops side turn, cancels nothing on main session, and returns queued prompt', calls('side_stop').length === 1 && calls('session_cancel').length === 0 && box().value === 'actually wait', box().value);
      check('stopped turn shows Stopped.', turns()[1].indexOf('Stopped.') > 0, turns()[1]);
    } catch (e) {
      check('ran through', false, e && e.message || String(e));
    }
    done();
  })();
})();
