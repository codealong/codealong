// Checks Jev's suggestion to send to a session on another machine (route.rs `on_other_machines`,
// route.ts `suggestions` with `machines`): the engine offers a connected machine's sessions too,
// and when Jev picks one, its row in Suggested names the session and carries the machine's badge,
// as a found row does; its tooltip leaves out opening it where it lives; ⏎ sends what's typed to
// it by its key there (`@<short>:…`), which the engine passes to that machine.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_DEVICES=scripts/preview/devices-sample.json PREVIEW_ROUTE=scripts/preview/route-sample.json scripts/preview.sh quick '' scripts/preview/quick-route-devices-check.js
(function () {
  // This runs before the app's script: a session on the Mac mini gets a title nothing else has,
  // and Jev's answer picks it.
  var WORD = 'q' + Math.random().toString(36).slice(2, 10) + 'xz';
  var picked = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd === 'route_quick') {
      return p.then(function (r) {
        if (picked) r.sessions = [{ id: picked.key, p: 0.9 }].concat(r.sessions.slice(1));
        r.action = 'send';
        return r;
      });
    }
    if (cmd !== 'devices') return p;
    return p.then(function (view) {
      view.lanes.forEach(function (l) {
        if (!l.device || !l.device.online) return;
        l.sessions.forEach(function (s) {
          if (s.visitor || s.archived || s.status === 'needs' || s.asks) return;
          if (!picked || picked.key === s.key) {
            s.title = 'Tidy the ' + WORD + ' notes';
            picked = { laneId: l.id, key: s.key, device: l.device.name };
          }
        });
      });
      return view;
    });
  };

  var input = function () { return q('.ca-quick-input textarea'); };
  var suggestions = function () { return all('.ca-quick-row.is-suggest:not(.is-note):not(.is-stale)'); };
  var rowFor = function () { return suggestions().filter(function (r) { return r.textContent.indexOf(WORD) >= 0; })[0]; };

  localStorage.setItem('codealong.quick.project', 'All projects');
  var run = async function () {
    await until(function () { return !!input() && calls('devices').length > 0 && calls('quick_ready').length > 0; }, 30000, 'the panel and the devices');
    // The devices' answer is read, and a session picked from it, once it comes back.
    await until(function () { return !!picked; }, 5000, 'a session on the mini').catch(function () {});
    if (!picked) {
      check('a session on a connected machine', false, 'devices-sample.json lent the mini no session Jev could send to');
      return done();
    }
    type(input(), 'Tidy up the notes we left half done yesterday');
    await until(function () { return !!rowFor(); }, 10000, 'a suggestion for the session there').catch(function () {});
    var row = rowFor();
    check('Jev’s pick on another machine is suggested', !!row, suggestions().map(function (r) { return r.textContent.slice(0, 60); }).join(' | '));
    if (!row) return done();
    var title = q('.ca-quick-row-title', row);
    check('it names the session, under who else could take it', /^Tidy the /.test(title.textContent) && /^Or send it to/.test(row.closest('.ca-quick-group').textContent), title.textContent);
    var badge = q('.ca-devbadge', row);
    check('its row says the machine', !!badge && badge.textContent.indexOf('Mac mini') >= 0, badge ? badge.textContent : row.innerHTML);
    check('with where it works and how it stands beside its name', / · .+ · \S/.test(q('.ca-quick-row-why', row).textContent), row.innerHTML);
    check('it fits its row', row.scrollWidth <= row.clientWidth + 1 && Math.round(row.getBoundingClientRect().height) === Math.round(suggestions()[0].getBoundingClientRect().height), row.scrollWidth + ' > ' + row.clientWidth);
    check('its tooltip offers showing it, as for a session here', row.title.indexOf('⌥⏎ shows the session in the main window') >= 0, row.title);
    if (row !== suggestions()[0]) note('it isn’t first: ' + suggestions()[0].textContent.slice(0, 60));
    var before = sent('send_to_session').length;
    // A click on a row the pointer didn't move onto selects it; the next does it.
    row.click();
    await until(function () { return sent('send_to_session').length > before || (!!rowFor() && rowFor().classList.contains('is-active')); }, 5000, 'the row selected').catch(function () {});
    if (sent('send_to_session').length === before && rowFor()) rowFor().click();
    await until(function () { return sent('send_to_session').length > before; }, 5000, 'a send').catch(function () {});
    var asked = sent('send_to_session').slice(before).pop();
    check('picking it sends what’s typed to it there, by its key on this machine', !!asked && asked.key === picked.key && /notes we left/.test(asked.text), JSON.stringify(asked));
    done();
  };
  setTimeout(function () { run().catch(stopped); }, 500);
})();
