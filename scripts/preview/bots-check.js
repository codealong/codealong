// Checks bots in Sessions (bots.ts, BotFace.tsx): they lead the list under Bots (BotRows.tsx), a bot's session
// with its helpers at work on its chip, which lists them under it, and a bot with no session as a
// stand-in, which is no session; the
// stand-in's panel is a session's with nothing said yet (its name, and its face, which
// opens its settings, whose Its work has what wakes it and its earlier sessions, and whose Notes has
// all of its notes as a document, with the way to the file in the Finder and your editor; an
// empty conversation saying what starts one), its box writes to the bot, and its menu is the bot's (Wake now, Pause its schedules, Edit bot…),
// asking nothing of a session; a bot's session is headed by its face, which says whose it is, with no
// lines over its title and no switch from its conversation, and opens the bot's settings, where Its
// work has what wakes it and its earlier sessions; its menu starts it afresh as the bot's, pauses its schedules, and
// opens the bot's settings, where May wake sessions is off until you turn it on, and only while
// it may message sessions.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bots-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var botOps = function () { return sent('bot_op').map(function (a) { return a.op; }); };
  // What a bot's notes name from its own folder is there.
  mockInvoke({
    file_look: function (a) {
      var dir = a.roots[0] || '';
      return a.files.map(function (f) { return /\/bots\/b-rel$/.test(dir) && f.path === 'state/obligations.json' ? { path: dir + '/' + f.path, name: 'obligations.json', shown: dir + '/' + f.path, kind: 'file', size: 812, changed: Date.now() } : null; });
    },
  });
  say('bots check: waiting for Sessions');
  until(function () { return rowOf('bot:b-rel'); }, 20000, 'the bot with no session’s row')
    .then(function (stand) {
      var section = q('.ca-orchestrators');
      check('the bots lead the list under a heading of their own', /^Bots/.test((q('.ca-bay-toggle', section) || {}).textContent || ''), section.textContent.slice(0, 120));
      check('a bot with no session says what wakes it', /No session · wakes/.test(stand.textContent), stand.textContent);
      var live = rowOf('claude:claude:api-openapi');
      check('a bot’s session is listed under Bots', !!live && /Security obligations/.test(live.textContent));
      var nested = function () { return all('.ca-orchestrators .ca-lane.is-nested').map(function (r) { return r.textContent; }); };
      var atWork = function (t) { return /Rotate the staging API keys/.test(t) || /Check branch protection/.test(t); };
      // Its helpers at work ride on its row's helpers chip, not in rows of their own (boardLists.ts
      // `botFamilyListed`), till the chip's double-click lists them all under it.
      check('its helpers at work aren’t rows under it', !nested().some(atWork), nested().join(' | '));
      var chip = q('.ca-helperschip', live);
      check('they ride on its helpers chip', !!chip && all('.ca-helperschip-glyphs > *', chip).length >= 2, live && live.textContent);
      var keys = all('[id^="row-"]').map(function (r) { return r.id; });
      check('its session is listed once', keys.filter(function (k) { return /::claude:claude:api-openapi$/.test(k); }).length === 1, keys.join(' '));
      chip.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, button: 0 }));
      return until(function () { return nested().filter(atWork).length === 2; }, 5000, 'its helpers at work listed under it, from its chip').then(function () {
        check('its chip’s double-click lists them under it', true);
        press(stand);
        return until(function () { return q('.ca-botinsp'); }, 5000, 'the bot’s own panel');
      });
    })
    .then(function (panel) {
      var face = q('.ca-panelhead .ca-botmark', panel);
      check('its panel is a session’s, its title the bot’s name', /Release captain/.test((q('.ca-sessinsp-title', panel) || {}).textContent || ''));
      check('its face says what it’s named by, and that it has no session', !!face && /^bot:release\nThe bot Release captain, with no session now/.test(face.title), face && face.title);
      check('its conversation says what starts one', /No session yet: what you write below starts one/.test((q('.ca-botinsp-empty', panel) || {}).textContent || ''));
      check('and its standing prompt is in its settings, not here', !q('.ca-schedinsp-prompt', panel) && !/release captain\. When/.test(panel.textContent));
      check('no session’s conversation is asked for', sent('session_page').every(function (a) { return !/^bot:/.test(a.key); }), JSON.stringify(sent('session_page').map(function (a) { return a.key; })));
      face.click();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its settings, from its face').then(function (dlg) {
        all('[role="tab"]', dlg).filter(function (t) { return /Its work/.test(t.textContent); })[0].click();
        return until(function () { return q('.ca-botdlg-work'); }, 5000, 'its work');
      });
    })
    .then(function (work) {
      check('its work lists the schedules that wake it', /Monday release prep/.test(work.textContent));
      check('and its earlier sessions', /Session 6/.test(work.textContent) && /marked done/.test(work.textContent));
      q('#ca-botdlg-notes-tab').click();
      return until(function () { return q('.ca-botnotes-doc h2, .ca-botnotes-doc table'); }, 5000, 'its notes');
    })
    .then(function () {
      var notes = q('.ca-botnotes');
      check('its notes are drawn as a document, all of them', /Staging API keys/.test(notes.textContent) && !!q('table', notes) && !/\*\*|\| ---/.test(notes.textContent), notes.textContent.slice(0, 400));
      check('with when it wrote them', /^Written \d+d ago/.test(q('.ca-botnotes-head', notes).textContent), q('.ca-botnotes-head', notes).textContent);
      check('and nothing of it wider than the page', notes.scrollWidth <= notes.clientWidth, notes.scrollWidth + ' > ' + notes.clientWidth);
      var press = function (label) { all('button', notes).filter(function (b) { return b.textContent.trim() === label; })[0].click(); };
      press('Show in Finder');
      press('Open');
      var file = /\/bots\/b-rel\/notes\.md$/;
      check('Show in Finder shows the file', sent('reveal_file').some(function (a) { return file.test(a.path); }), JSON.stringify(sent('reveal_file')));
      check('and Open opens it in your editor', sent('edit_file').some(function (a) { return file.test(a.path); }), JSON.stringify(sent('edit_file')));
      // One written without its start is found from the bot's own folder.
      return until(function () { return all('.ca-ic-path', notes).filter(function (c) { return c.textContent === 'state/obligations.json'; })[0]; }, 5000, 'a file its notes name');
    })
    .then(function (named) {
      check('a file they name is looked for from the bot’s own folder', sent('file_look').some(function (a) { return /\/bots\/b-rel$/.test(a.roots[0]); }), JSON.stringify(sent('file_look').slice(-1)));
      named.click();
      return until(function () { return q('.ca-fileview'); }, 5000, 'its preview');
    })
    .then(function (preview) {
      check('and opens in the file preview, over the settings', /obligations\.json/.test(preview.textContent) && !!q('.ca-botdlg') && !q('.ca-botdlg').contains(preview));
      q('[aria-label="Close"]', preview).click();
      return until(function () { return !q('.ca-fileview'); }, 3000, 'the preview closed');
    })
    .then(function () {
      check('and closing that leaves its notes up', !!q('.ca-botnotes-doc'));
      all('button', q('.ca-botdlg')).filter(function (b) { return b.textContent.trim() === 'Cancel'; })[0].click();
      return until(function () { return !q('.ca-botdlg'); }, 3000, 'its settings closed').then(function () {
        var panel = q('.ca-botinsp');
        // Its box has a session's: where its sessions run, the account they start on, and Send.
        var placeChip = q('.ca-botbox .ca-composer-who .ca-boxplace .ca-modemenu-chip', panel);
        check('its box says where its sessions run', !!placeChip && /Out of sight|Background|Terminal|In Codealong/.test(placeChip.textContent), placeChip && placeChip.textContent);
        check('and the account they start on', !!q('.ca-botbox .ca-composer-buttons .ca-modelmenu-chip', panel));
        check('and Send', !!q('.ca-botbox .ca-composer-send[aria-label="Send"]', panel));
        placeChip.click();
        return until(function () { return all('.ca-botbox .ca-boxplace .ca-picker .ca-picker-opt', panel).length > 0; }, 3000, 'its place menu').then(function () {
          var lines = all('.ca-botbox .ca-boxplace .ca-picker .ca-picker-opt', panel);
          check('it offers out of sight, then where its account starts sessions', lines.length > 1 && /Out of sight/.test(lines[0].textContent), lines.map(function (o) { return o.textContent.trim(); }).join(' | '));
          lines[1].click();
          return until(function () { return botOps().some(function (o) { return o.op === 'save' && o.bot.id === 'b-rel'; }); }, 5000, 'its place saved');
        }).then(function () {
          var saved = botOps().filter(function (o) { return o.op === 'save'; })[0].bot;
          check('a place picked is saved to the bot', !!saved.place && saved.prompt.length > 0, JSON.stringify({ place: saved.place, prompt: saved.prompt.slice(0, 30) }));
        }).then(function () {
        var box = q('.ca-botbox-text', panel);
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'Draft the notes for v2.15');
        box.dispatchEvent(new Event('input', { bubbles: true }));
        return wait(50).then(function () {
          box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
          return until(function () { return botOps().some(function (o) { return o.op === 'send'; }); }, 5000, 'a message sent to it');
        });
        });
      });
    })
    .then(function () {
      var send = botOps().filter(function (o) { return o.op === 'send'; })[0];
      check('its box writes to the bot', send.id === 'b-rel' && send.text === 'Draft the notes for v2.15', JSON.stringify(send));
      rightClick(rowOf('bot:b-rel'));
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      ['Wake now', 'Pause its schedules', 'Edit bot…'].forEach(function (l) { check('its menu has ' + l, labels.indexOf(l) >= 0, labels.join(' | ')); });
      ['Mark as done', 'Archive', 'Pin'].forEach(function (l) { check('its menu has no ' + l, labels.indexOf(l) < 0, labels.join(' | ')); });
      menuItem('Wake now')();
      return until(function () { return botOps().some(function (o) { return o.op === 'fresh' && o.id === 'b-rel'; }); }, 5000, 'Wake now asked of the bot');
    })
    .then(function () {
      press(rowOf('claude:claude:api-openapi'));
      return until(function () { return all('.ca-panelhead .ca-botmark').filter(function (c) { return /bot:security/.test(c.title); })[0]; }, 5000, 'its face over its session');
    })
    .then(function (face) {
      check('its face says whose session it is, with how it stands at its corner', /^bot:security\nSession 14 of the bot/.test(face.title) && !!q('.ca-botmark-badge .ca-glyph', face), face.outerHTML.slice(0, 300));
      // Asked 2026-12-24: the face stands level with its name and status together, and what came of it hangs close under its middle.
      var at = face.getBoundingClientRect(), name = q('.ca-panelhead-name > h3').getBoundingClientRect(), under = q('.ca-panelhead-under').getBoundingClientRect();
      check('its face is level with its name and the status under that', under.height > 10 && Math.abs((at.top + at.bottom) / 2 - (name.top + under.bottom) / 2) <= 1, JSON.stringify([at.top, at.bottom, name.top, under.bottom]));
      var thread = q('.ca-sessinsp-head > .ca-sessinsp-tree .ca-sessinsp-elbow').getBoundingClientRect();
      check('and its helpers hang close under the middle of it', Math.abs(thread.left - (at.left + at.right) / 2) <= 1.5 && thread.top >= at.bottom && thread.top - at.bottom <= 8, JSON.stringify([thread.left, thread.top, at.left, at.right, at.bottom]));
      check('no line over its title says so', !q('.ca-sessinsp-head .ca-sessinsp-kin.is-bot'));
      check('nor does it switch from its conversation to its bot', !q('.ca-botface-seg') && !q('.ca-botface-wrap'));
      face.click();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its bot’s settings, from its face');
    })
    .then(function (dlg) {
      var work = all('[role="tab"]', dlg).filter(function (t) { return /Its work/.test(t.textContent); })[0];
      check('its settings have Its work', !!work);
      work.click();
      return until(function () { return q('.ca-botdlg-work'); }, 3000, 'its work');
    })
    .then(function (face) {
      check('its work shows what wakes it', /Weekday sweep/.test(face.textContent) && /Vulnerability scan/.test(face.textContent), face.textContent.slice(0, 300));
      check('and the sessions before this one', /Session 13/.test(face.textContent) && /grew past the context cap/.test(face.textContent) && /started afresh/.test(face.textContent));
      all('button', q('.ca-botdlg')).filter(function (b) { return b.textContent.trim() === 'Cancel'; })[0].click();
      return until(function () { return !q('.ca-botdlg'); }, 3000, 'its settings closed');
    })
    .then(function () {
      rightClick(rowOf('claude:claude:api-openapi'));
      return wait(100);
    })
    .then(function () {
      var labels = menuLabels();
      check('its session’s menu starts it afresh', labels.indexOf('Start afresh') >= 0, labels.join(' | '));
      check('and pauses, archives and edits its bot, at its top', labels.indexOf('Pause its schedules') === labels.indexOf('Start afresh') + 1 && labels.indexOf('Archive bot…') === labels.indexOf('Start afresh') + 2 && labels.indexOf('Edit bot…') === labels.indexOf('Start afresh') + 3, labels.join(' | '));
      menuItem('Pause its schedules')();
      check('its schedules paused as the bot’s', botOps().some(function (o) { return o.op === 'pause' && o.id === 'b-sec' && o.paused === true; }));
      menuItem('Start afresh')();
      return until(function () { return botOps().some(function (o) { return o.op === 'fresh' && o.id === 'b-sec'; }); }, 5000, 'its bot asked to start afresh');
    })
    .then(function () {
      check('as its bot', true);
      rightClick(rowOf('claude:claude:api-openapi'));
      return wait(100);
    })
    .then(function () {
      menuItem('Edit bot…')();
      return until(function () { return q('.ca-botdlg'); }, 5000, 'its bot’s settings');
    })
    .then(function (dlg) {
      check('Edit bot… opens its bot’s settings', /Security obligations/.test((q('input.ca-botdlg-name', dlg) || {}).value || ''), (q('input.ca-botdlg-name', dlg) || {}).value);
      var option = function (label) { return all('.ca-check', dlg).filter(function (l) { return l.textContent.trim() === label; })[0]; };
      var wake = option('May wake sessions');
      check('its messages go as yours only once you let it', !!wake && !q('input', wake).checked && !q('input', wake).disabled, wake && wake.outerHTML.slice(0, 200));
      q('input', option('May message sessions')).click();
      return wait(50).then(function () {
        check('and never while it may not message sessions', q('input', option('May wake sessions')).disabled);
        done();
      });
    }, stopped);
})();
