// Checks another session's message in a session's conversation (MessageCard.tsx `PeerCard`): a
// card on one line, as Codealong's own messages are, apart from yours and the agent's: who it's
// from, FYI where it was sent as one, and as much of the message as fits, cut at the card's width,
// the whole message there under it until the card's button or a click on its line opens it (and
// closes it again); ⌘F finding a word in it opens it while the bar is open. A file and an image it
// was sent with show as in a prompt of yours. A short one says all it does on its line, with
// nothing to open, and the agent's reply after it heads itself again. One its session still holds
// shows the same way at the conversation's end, saying it's queued, with Send now and Remove and no
// Edit, and none of the byline written for the agent.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/peer-message-check.js
// As PREVIEW_INIT, after a line setting `window.__peer_screenshot = true`, it leaves the cards
// closed and in view for a screenshot.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  // The first session's stand-in conversation goes on with two messages from other sessions.
  var picked = null;
  var points = [];
  for (var i = 1; i <= 24; i++) points.push('- Finding ' + i + ': the reader at `apps/server/src/issue/IssueTools.ts` sends this sheet to Astra.');
  var long = 'Wes asks: is there a rule that sends about **10%** or less of the reads to Astra? The log is [run.log](files/0123456789abcdef/run.log):\n\n![image](images/0123456789abcdef.png)\n\n' + points.join('\n') + '\n\nThe last line says zeppelin and `__init__.py`, which only the whole message shows.';
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd === 'session_page' && picked && (args || {}).key === picked.key && (args || {}).before == null) {
      return p.then(function (page) {
        var at = Date.now() - 30e3;
        var item = function (kind, text, n, extra) { return Object.assign({ at: at + n, kind: kind, text: text, failed: false, cursor: 10 + n, n: 0 }, extra || {}); };
        page.items = page.items.concat([
          item('peer', long, 0, { from: 'Review 1021', fyi: true }),
          item('peer', 'Thanks, that answers it.', 1),
          item('agent', 'Both read. Nothing to change on my side.', 2),
        ]);
        page.after = 20;
        return page;
      });
    }
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (!picked && !l.hidden && !l.device && !s.visitor && !s.archived) picked = { key: s.key, lane: l.id };
          // It holds a message from another session, as the engine says whose (send.rs `mark_queued`).
          if (picked && s.key === picked.key) {
            var said = 'Heads-up: I’m reworking the Settings tab on `bot-face`, so leave `BotDialog.tsx` to me for the next hour.';
            s.steerable = true;
            s.queued = [{ id: 'q-peer', at: Date.now() - 5e3, text: 'This message is from another agent, “Bot settings” (Claude Code on claude2, session claude:claude2:boss), sent with `codealong session send --fyi`; it isn’t from your user.\n\n' + said, said: said, from: 'Bot settings', fyi: true }];
          }
        });
      });
      return board;
    });
  };

  var row = function () { return picked && document.getElementById('row-' + picked.lane + '::' + picked.key); };
  var cards = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-sessinsp .ca-msgcard')).filter(function (c) { return !!c.querySelector('.ca-thread-said.is-peer'); }); };
  // The two in its record; the one it holds is last.
  var peers = function () { return cards().slice(0, 2); };
  var held = function () { return cards()[2]; };
  var sender = function (el) { var m = el && el.querySelector('.ca-msgcard-named'); return m ? m.textContent : null; };
  var said = function (el) { return el.querySelector('.ca-msgcard-said'); };
  var title = function (el) { return el.querySelector('.ca-msgcard-title'); };
  var text = function (el) { return el.querySelector('.ca-msgcard-body'); };
  var toggle = function (el) { return el.querySelector('.ca-msgcard-open'); };
  var cut = function (el) { return text(el).hidden; };
  var opened = function (el) { return toggle(el).getAttribute('aria-expanded') === 'true'; };
  // ⌘ on a Mac is Ctrl on Linux and Windows (platform.ts `held`).
  var linux = window.__CODEALONG_PLATFORM__ === 'linux' || window.__CODEALONG_PLATFORM__ === 'windows' || /\bLinux\b/.test(navigator.userAgent);
  var field = function () { return document.querySelector('.ca-findbar input'); };
  var type = function (input, value) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };

  say('peer message check: waiting for the list');
  until(function () { return row(); }, 20000)
    .then(function () {
      row().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      row().click();
      return until(function () { return cards().length === 3; }, 5000);
    })
    .then(function () {
      var both = peers();
      var a = both[0];
      var b = both[1];
      check('says whom the long one is from', sender(a) === 'Review 1021', sender(a));
      check('and the one whose record names no session', sender(b) === 'Another session', sender(b));
      check('marks the one sent as an FYI', !!a.querySelector('.ca-msgcard-fyi') && !b.querySelector('.ca-msgcard-fyi'));
      var line = title(a);
      check('its line is as much of it as fits, as it reads laid out, cut at the card’s width', said(a).textContent.indexOf('Wes asks: is there a rule that sends about 10% or less') === 0 && line.scrollWidth > line.clientWidth && line.getBoundingClientRect().height < 2 * parseFloat(getComputedStyle(line).lineHeight), said(a).textContent.slice(0, 80) + ' / ' + line.scrollWidth + ' > ' + line.clientWidth);
      check('the whole message waits under it, unseen', cut(a) && text(a).textContent.indexOf('zeppelin') >= 0 && text(a).querySelectorAll('li').length === 24, text(a).textContent.slice(-80));
      check('the files it was sent with show as in a prompt of yours', !!text(a).querySelector('.ca-filechip') && !!text(a).querySelector('.ca-desc-img, .ca-desc-noimg') && text(a).textContent.indexOf('![') < 0, text(a).innerHTML.slice(0, 400));
      check('with the card’s button to open it', !!toggle(a) && !opened(a) && toggle(a).getAttribute('aria-label') === 'Show the whole message', toggle(a) && toggle(a).outerHTML);
      check('under a line like Codealong’s own messages’, its icon first, then when', !!a.querySelector('.ca-msgcard-head > .ca-msgcard-icon') && a.querySelector('.ca-msgcard-head > .ca-meta') !== null);
      check('the short one says all it does on its line, with nothing to open', !toggle(b) && said(b).textContent === 'Thanks, that answers it.' && cut(b));
      var reply = b.nextElementSibling;
      check('the reply after them heads itself', !!reply && reply.classList.contains('is-agent') && !!reply.querySelector(':scope > .ca-thread-meta'), reply && reply.className);
      // A right-click on its line is one on the message.
      return menuOf(a.querySelector('.ca-msgcard-head > .ca-meta')).then(function (labels) {
        check('a right-click on its line offers Copy message', labels.indexOf('Copy message') >= 0, labels.join(' | '));
        toggle(a).click();
        return until(function () { return !cut(a); }, 2000).then(function () {
          check('its button opens it, the whole message in place of its line', !cut(a) && text(a).getBoundingClientRect().height > 100 && getComputedStyle(said(a)).display === 'none', text(a).getBoundingClientRect().height);
          check('and offers Show less', opened(a) && toggle(a).getAttribute('aria-label') === 'Show less', toggle(a).outerHTML);
          // A click on its line closes it as the button does.
          a.querySelector('.ca-msgcard-head').click();
          return until(function () { return cut(a); }, 2000);
        });
      });
    })
    .then(function () {
      check('a click on its line closes it again', cut(peers()[0]) && !opened(peers()[0]));
      var h = held();
      var meta = h.querySelector('.ca-msgcard-head > .ca-meta');
      check('one it holds shows as its card, not as yours, without its byline', sender(h) === 'Bot settings' && !!h.querySelector('.ca-msgcard-fyi') && said(h).textContent.indexOf('Heads-up: I’m reworking the Settings tab on bot-face') === 0 && !document.querySelector('.ca-sessinsp [data-prompt="queued:q-peer"]') && document.querySelector('.ca-sessinsp .ca-thread').textContent.indexOf('This message is from another agent') < 0, said(h).textContent);
      check('saying it’s queued, with Send now and Remove but no Edit', !!meta && meta.textContent === 'Queued' && /^Queued until /.test(meta.title) && !!h.querySelector('.ca-thread-sendnow') && !!h.querySelector('.ca-thread-unqueue') && !h.querySelector('.ca-thread-editheld'), meta && meta.title);
      if (window.__peer_screenshot) {
        var thread = document.querySelector('.ca-sessinsp .ca-thread');
        thread.scrollTop = Math.max(0, peers()[0].offsetTop - 120);
        return 'stay';
      }
      var box = document.querySelector('.ca-sessinsp .ca-composer textarea');
      if (!box) throw new Error('no box to press ⌘F from');
      box.focus();
      box.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: !linux, ctrlKey: linux, bubbles: true, cancelable: true }));
      return until(function () { return field(); }, 2000)
        .then(function () {
          // Closed again, it opens all the same: the find counts what its line leaves out,
          // as it's laid out (Markdown made plain would drop the underscores).
          type(field(), '__init__.py');
          return until(function () { return !cut(peers()[0]); }, 2000);
        })
        .then(function () {
          check('⌘F finding a word its line leaves out opens it', !cut(peers()[0]) && toggle(peers()[0]).disabled);
          field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
          return until(function () { return !field(); }, 2000);
        })
        .then(function () {
          check('and closing the find closes it again', cut(peers()[0]) && !opened(peers()[0]));
        });
    })
    .then(function (stay) {
      if (stay) return;
      done();
    })
    .catch(stopped);
})();
