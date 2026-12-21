// Checks a session owned by a configured `[apps.session_target]` app (HostAppBits.tsx,
// LaneRow.tsx, SessionHeader.tsx, SessionReply.tsx, menus.ts): its configured app name shows as a
// chip on two-line and slim rows and in the detail header, Open in <app> replaces Resume in, the
// detail footer tells you it runs in <app> with no reply box or suggested replies, Details shows
// Runs in <app> instead of a CLI Resume command, and an unopenable host-app session hides Open
// while still never offering Resume in a terminal.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/host-app-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/host-app-check.js
(function () {
  localStorage.setItem('codealong.sessionRows', 'two');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.setItem('codealong.sessionGroup', 'none');

  var read = function (url) {
    var xhr = new XMLHttpRequest();
    xhr.open('GET', url, false);
    xhr.send();
    return JSON.parse(xhr.responseText);
  };
  var board = read('./board.json');
  var picked = null;
  var pickedLane = null;
  board.lanes.forEach(function (l) {
    l.sessions.forEach(function (s) {
      if (!picked && s.hostApp && !s.visitor && !s.archived && !l.hidden && !l.device) {
        picked = s;
        pickedLane = l;
      }
    });
  });
  if (!picked) { stopped('no session hosted by a configured session-target app'); return; }

  localStorage.setItem('codealong.project', pickedLane.project);
  var appName = picked.hostApp.name;
  var rowId = 'row-' + pickedLane.id + '::' + picked.key;
  var rowEl = function () { return document.getElementById(rowId); };
  var opens = function () { return calls('open_target').map(function (c) { return c[1].targetId; }); };

  say('host-app check: ' + picked.key + ' in ' + appName);
  until(function () { return !!rowEl(); }, 20000, 'hosted session row not rendered')
    .then(function () {
      var chip = q('.ca-hostappchip', rowEl());
      check('two-line row shows the host app chip', !!chip && chip.textContent.trim() === appName, chip ? chip.textContent : 'none');

      // Right-click menu: Open in <app>, no Resume in / Carry on / Try again / Move to.
      rightClick(rowEl());
      return until(function () { return menuLabels().length > 0; }, 3000, 'row menu did not open').then(function () {
        var labels = menuLabels();
        check('row menu offers Open in ' + appName, labels.indexOf('Open in ' + appName) >= 0, labels.slice(0, 6).join(' | '));
        var forbidden = labels.filter(function (l) { return /^Resume in\b|^Carry on in\b|^Try again\b|^Move to (?!top$)/.test(l); });
        check('row menu never offers Resume in, Carry on, Try again, or Move to', forbidden.length === 0, forbidden.join(' | '));
      });
    })
    .then(function () {
      // Select the row to inspect the detail panel.
      rowEl().dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      rowEl().click();
      return until(function () { return !!q('.ca-sessinsp .ca-hostapp-foot'); }, 5000, 'host-app footer not shown in detail panel');
    })
    .then(function () {
      var headerChip = q('.ca-sessinsp .ca-sessinsp-links .ca-hostappchip');
      check('detail header shows the host app chip', !!headerChip && headerChip.textContent.trim() === appName, headerChip ? headerChip.textContent : 'none');

      var openBtn = q('.ca-sessinsp .ca-sessinsp-tools .ca-split-main') || q('.ca-sessinsp .ca-sessinsp-tools button');
      check('detail header offers Open in ' + appName + ' instead of Resume in', !!openBtn && openBtn.textContent.trim() === 'Open in ' + appName, openBtn ? openBtn.textContent : 'none');

      var foot = q('.ca-sessinsp .ca-hostapp-foot');
      check('detail footer says it runs in ' + appName, !!foot && foot.textContent.indexOf('Runs in ' + appName) >= 0, foot ? foot.textContent : 'none');
      check('detail panel renders no reply textarea', !q('.ca-sessinsp .ca-composer textarea'), 'found textarea');
      check('detail panel renders no suggested replies', !q('.ca-sessinsp .ca-suggest'), 'found suggestions');

      // Clicking the footer's Open button calls open_target with s|<key>|target.
      var footBtn = q('button', foot);
      check('detail footer has Open in ' + appName + ' button', !!footBtn && footBtn.textContent.trim() === 'Open in ' + appName, footBtn ? footBtn.textContent : 'none');
      var before = opens().length;
      footBtn.click();
      return until(function () { return opens().length > before; }, 2000, 'footer Open button did not invoke open_target').then(function () {
        check('footer Open button targets s|<key>|target', opens().pop() === picked.openTarget, opens().slice(-1)[0]);
      });
    })
    .then(function () {
      // Open Details and confirm Runs in <app> replaces Resume.
      var detailsBtn = q('.ca-sessinsp button[aria-label="Details"]');
      check('Details toggle is present', !!detailsBtn, 'none');
      if (detailsBtn) detailsBtn.click();
      return until(function () { return !!q('.ca-sessinsp .ca-kv'); }, 2000, 'Details did not open').then(function () {
        var kv = q('.ca-sessinsp .ca-kv').textContent;
        check('Details shows Runs in ' + appName, kv.indexOf('Runs in') >= 0 && kv.indexOf(appName) >= 0, kv);
        check('Details hides the CLI Resume command', kv.indexOf('Resume') < 0, kv);
      });
    })
    .then(function () {
      // Switch to one-line rows and confirm the host app chip still appears.
      return until(function () { return viewChoice('One line', 'Rows'); }, 3000, 'One line toggle behind View').then(function (rowsBtn) {
        rowsBtn.click();
        return until(function () { return rowEl() && rowEl().classList.contains('is-slim'); }, 3000, 'row did not switch to slim').then(function () {
          var slimChip = q('.ca-hostappchip', rowEl());
          check('slim row still shows the host app chip', !!slimChip && slimChip.textContent.trim() === appName, slimChip ? slimChip.textContent : 'none');
        });
      });
    })
    .then(function () {
      // Push a board update where the session is hosted by the app but not openable: Open button
      // hides, notice stays, and Resume in never comes back.
      var copy = JSON.parse(JSON.stringify(board));
      copy.lanes.forEach(function (l) {
        if (l.id !== pickedLane.id) return;
        l.sessions.forEach(function (s) {
          if (s.key !== picked.key) return;
          s.hostApp = { name: appName, openable: false };
          s.noOpen = true;
        });
        l.targets.forEach(function (t) {
          if (t.id === picked.openTarget) {
            t.label = 'Runs in ' + appName;
            t.disabled = true;
          }
        });
      });
      window.__emit('board', copy);
      return until(function () {
        var foot = q('.ca-sessinsp .ca-hostapp-foot');
        return !!foot && !q('button', foot);
      }, 3000, 'unopenable footer did not update').then(function () {
        var foot = q('.ca-sessinsp .ca-hostapp-foot');
        check('unopenable session keeps the Runs in notice and hides footer Open button', !!foot && foot.textContent.indexOf('Runs in ' + appName) >= 0 && !q('button', foot), foot ? foot.textContent : 'none');
        var headerText = (q('.ca-sessinsp .ca-sessinsp-tools') || {}).textContent || '';
        check('unopenable session never falls back to Resume in', headerText.indexOf('Resume') < 0 && headerText.indexOf('Open in ' + appName) < 0, headerText);
      });
    })
    .then(done)
    .catch(stopped);
})();
