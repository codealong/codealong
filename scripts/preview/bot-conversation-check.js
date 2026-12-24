// Checks a bot's conversation (BotConversation.tsx, botConversation.ts) in its session's panel:
// it shows in place of the session's record, with the bot's status beside its name; what its
// session said to you shows whole, with what a post is about as links; turns that said nothing to
// you fold into a line that opens to a line each; a turn that failed shows; a command you ran for its session shows as the command and what it printed; your last question is
// answered as it's written; a reply's own button shows the session's record, finding the reply's
// words there, the header's toggle goes back, and shows the record again; a
// turn of an earlier session, which the
// archive has once another took over, shows that session at its words; and a bot with no session and nothing
// said still says what starts one.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-conversation-check.js
(function () {
  window.__BOTS__ = { started: true, queued: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  say('bot conversation check: waiting for Sessions');
  until(function () { return rowOf('claude:claude:api-openapi'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      window.__stream = { key: window.__BOT_KEY__, text: 'Two things, and neither needs you yet.' };
      press(row);
      return until(function () { return q('.ca-botconv .ca-botconv-said'); }, 5000, 'its conversation');
    })
    .then(function () {
      var panel = q('.ca-sessinsp');
      var log = q('.ca-botconv', panel);
      check('its conversation shows in place of its session’s record', !!log && !q('.ca-thread:not(.ca-botconv)', panel));
      var titleEl = q('.ca-panelhead-name > .ca-sessinsp-title', panel);
      var statusEl = q('.ca-panelhead-under > .ca-botconv-status', panel);
      var face = q('.ca-panelhead .ca-botmark', panel);
      var at = function (el) { return el.getBoundingClientRect(); };
      // Under its name, starting where it does, on one line that stops short of the head's buttons.
      var under = function () {
        var name = at(titleEl), status = at(statusEl), buttons = at(q('.ca-panelhead .ca-hotkeys', panel));
        return status.top >= name.bottom - 1 && Math.abs(status.left - name.left) < 1 && status.height < 20 && status.right <= buttons.left && name.right <= buttons.left;
      };
      var said = function () { return JSON.stringify({ name: at(titleEl), status: at(statusEl), face: at(face) }); };
      check('its face is ahead of its name, larger than a session’s emblem, and level with its name and status together', !!face && at(face).width >= 36 && at(face).right <= at(titleEl).left && Math.abs((at(face).top + at(face).bottom) / 2 - (at(titleEl).top + at(statusEl).bottom) / 2) <= 1, said());
      check('its status is under its name', !!statusEl && /2 at work · 1 asks you/.test(statusEl.textContent) && under(), said());
      check('and clear of what’s under the head', at(statusEl).bottom <= at(q('.ca-sessinsp-head', panel).firstElementChild).top, said());
      check('which comes close under it', at(q('.ca-sessinsp-tree', panel)).top - at(statusEl).bottom <= 8, said());
      var origStatus = statusEl.textContent, origTitle = titleEl.textContent;
      statusEl.textContent = '2 at work · 1 asks you · a PR to review · next sweep 9:00 · nothing else until the morning';
      check('a long status takes no room of its name’s, nor of the head’s buttons', titleEl.scrollWidth <= titleEl.clientWidth && under(), said());
      statusEl.textContent = origStatus;
      titleEl.textContent = 'Very long bot title that would otherwise consume the entire header row';
      check('a long name is cut short on its line, its status still under it', at(titleEl).height < 30 && under(), said());
      titleEl.textContent = origTitle;
      // As narrow as a panel gets, and as it opens: its tools (PanelHead.css, SessionHeader.css) are
      // each in their own place.
      var crowded = [300, 380, 460].map(function (width) {
        panel.style.width = width + 'px';
        var tools = q('.ca-sessinsp-tools', panel);
        var over = overlap(all('.ca-split-main, .ca-split-caret, :scope > .ca-btn', tools)) || overlap([tools, tools.nextElementSibling]);
        return over && 'at ' + width + 'px ' + over;
      }).filter(Boolean);
      panel.style.width = '';
      check('its tools aren’t over one another in a narrow panel, nor over the line beside them', crowded.length === 0, crowded.join(', '));
      check('where another session took over is a line across, saying why where it outgrew the context cap', /Session 14 took over: session 13 had grown past 300k tokens of context/.test((q('.ca-botconv-took', log) || {}).textContent || ''));
      var saids = all('.ca-botconv-said', log).map(function (s) { return s.textContent; });
      check('what it said to you shows whole', saids.some(function (t) { return /This week’s sweep/.test(t); }) && saids.some(function (t) { return /One: the session-signing key rotation/.test(t); }), saids.join(' | ').slice(0, 300));
      check('what a post is about shows as links to them', all('.ca-botconv-about .ca-sesslink', log).length >= 2, (q('.ca-botconv-about', log) || {}).innerHTML);
      check('a turn that failed shows, saying so', !!q('.ca-botconv-said.is-failed', log) && /ended in an error/.test(q('.ca-botconv-said.is-failed', log).textContent));
      var quiet = all('.ca-botconv-quiet', log);
      check('turns that said nothing fold into a line each run of them', quiet.length === 2 && /3 quiet turns/.test(quiet[0].textContent) && /1 quiet turn(?!s)/.test(quiet[1].textContent), quiet.map(function (x) { return x.textContent; }).join(' | '));
      check('folded, none shows its words', !/not in any lockfile/.test(log.textContent));
      check('your messages show as yours', all('.ca-thread-said.is-you', log).some(function (y) { return /What’s left before Friday/.test(y.textContent); }));
      var ran = all('.ca-thread-said.is-you', log).filter(function (y) { return !!q('.ca-thread-ran', y); })[0];
      check(
        'a command you ran for its session shows as the command and what it printed, marked failed, not the words that told it',
        !!ran && /! npm audit --omit=dev/.test(ran.textContent) && /1 high severity vulnerability/.test(ran.textContent) && !!q('.ca-thread-ranmeta.is-failed', ran) && !/user ran in terminal/.test(log.textContent),
        ran ? ran.textContent : log.textContent.slice(0, 300),
      );
      check('your last question is answered as it’s written', /Two things, and neither needs you yet/.test((q('.ca-botconv-said.is-writing', log) || {}).textContent || ''));
      var held = all('.ca-thread-said.is-you.is-ahead', log);
      check(
        'queued user messages show with Send now, Edit and Remove, while non-user queued messages stay out',
        held.length === 1 &&
          /Also check whether any repo is still on Node 18/.test(held[0].textContent || '') &&
          /Queued until this turn ends/.test(held[0].textContent || '') &&
          !!q('.ca-thread-sendnow', held[0]) &&
          !!q('.ca-thread-editheld', held[0]) &&
          !!q('.ca-thread-unqueue', held[0]) &&
          !/PR #61 was approved by ken/.test(log.textContent || ''),
        held.map(function (h) { return h.textContent; }).join(' | '),
      );
      q('.ca-botconv-quiet-head', quiet[0]).click();
      return until(function () { return all('.ca-botconv-quiet-list li', log).length === 3; }, 3000, 'the quiet turns opened');
    })
    .then(function () {
      var log = q('.ca-botconv');
      check('opened, each says what woke it and its last words', /Vulnerability scan: GHSA-8m2c: not in any lockfile/.test(log.textContent));
      var said14 = all('.ca-botconv-said', log).filter(function (x) { return /One: the session-signing key rotation/.test(x.textContent); })[0];
      var show = said14 && q('.ca-botconv-foot .ca-botconv-show', said14);
      check('a reply has the way to its turn in the session', !!show);
      var toggle = q('.ca-sessinsp-tools .ca-botconv-view');
      check('the header’s toggle is there, not pressed', !!toggle && toggle.getAttribute('aria-pressed') === 'false');
      check('the open button is left of it', !!toggle && !!toggle.previousElementSibling && toggle.previousElementSibling.classList.contains('ca-openin'));
      check('the turn’s button is out of sight with nothing on it', getComputedStyle(show).opacity === '0');
      show.focus();
      return until(function () { return show.matches(':focus-visible') && getComputedStyle(show).opacity === '1' && show; }, 3000, 'the turn’s button in sight with the keyboard on it');
    })
    .then(function (show) {
      check('the keyboard on a turn’s button shows it', true);
      show.blur();
      show.click();
      return until(function () { return q('.ca-botconv-bar'); }, 3000, 'the session’s record under its bar');
    })
    .then(function (bar) {
      var panel = q('.ca-sessinsp');
      check('the session’s record shows, the conversation gone', !q('.ca-botconv', panel) && !!q('.ca-thread', panel));
      check('the bar says which session it is', /Session 14 · began/.test(bar.textContent), bar.textContent);
      var field = q('.ca-findbar input');
      check('the reply’s words are found in it', !!field && /One: the session-signing key/.test(field.value), field && field.value);
      var back = q('.ca-sessinsp-tools .ca-botconv-view');
      check('the header’s toggle is pressed while the record shows, the open button still left of it', !!back && back.getAttribute('aria-pressed') === 'true' && !!q('.ca-sessinsp-tools .ca-openin'));
      back.click();
      return until(function () { return q('.ca-botconv'); }, 3000, 'the conversation again');
    })
    .then(function () {
      check('back in the conversation, the bar is gone', !q('.ca-botconv-bar'));
      q('.ca-sessinsp-tools .ca-botconv-view').click();
      return until(function () { return q('.ca-botconv-bar') && !q('.ca-botconv'); }, 3000, 'the record from the header’s Session');
    })
    .then(function () {
      q('.ca-sessinsp-tools .ca-botconv-view').click();
      return until(function () { return q('.ca-botconv'); }, 3000, 'the conversation once more');
    })
    .then(function () {
      var log = q('.ca-botconv');
      var editBtn = q('.ca-thread-said.is-you.is-ahead .ca-thread-editheld', log);
      check('editing a queued user message in the conversation puts it in the reply box', !!editBtn);
      editBtn.click();
      return until(function () {
        var box = q('.ca-composer-field textarea');
        return sent('session_unqueue').some(function (a) { return a.id === 'acp-q-user-1'; }) && box && /Also check whether any repo is still on Node 18/.test(box.value);
      }, 3000, 'queued message moved to reply box');
    })
    .then(function () {
      // A turn of session 13, which the archive has: shown from there, at its words, once the
      // conversation read back in has it.
      return until(function () {
        var said13 = all('.ca-botconv-said').filter(function (x) { return /Session 13 kept the triage notes/.test(x.textContent); })[0];
        return said13 && q('.ca-botconv-show', said13);
      }, 3000, 'session 13’s reply');
    })
    .then(function (show13) {
      show13.click();
      return until(function () { return sent('show_main').length > 0; }, 3000, 'the main window asked to show it');
    })
    .then(function () {
      var shown = sent('show_main').map(function (a) { return a.reveal || {}; });
      check('a turn of an earlier session shows that session, from the archive, at its words', shown.some(function (r) { return r.kind === 'session' && r.key === 'claude:claude:sec-13' && /^Session 13 kept the triage notes/.test(r.find || ''); }), JSON.stringify(shown));
      press(rowOf('bot:b-rel'));
      return until(function () { return q('.ca-botinsp'); }, 5000, 'the bot with no session’s panel');
    })
    .then(function (panel) {
      check('a bot with nothing said still says what starts its session', !!q('.ca-botinsp-empty', panel) && !q('.ca-botconv', panel));
      check('and its conversation isn’t asked for while there’s none', sent('bot_conversation').every(function (a) { return a.bot === 'b-sec'; }), JSON.stringify(sent('bot_conversation')));
      done();
    })
    .catch(stopped);
})();
