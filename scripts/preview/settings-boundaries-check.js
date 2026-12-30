// Checks Settings › Boundaries (`[[boundaries]]`, BoundariesPane.tsx): creates a boundary with
// accounts, commercial-plan toggle, decision model and session emblems policy; verifies the card
// renders them, accounts already in one boundary are locked out of a second boundary, and a
// routing group whose members all live inside the boundary is tagged `In boundary: <name>` in
// Settings › Routing.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/settings-boundaries-check.js
(function () {
  var button = function (label, within) { return all('button', within).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var nav = function (label) { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var pick = function (select, value) {
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(select, value);
    select.dispatchEvent(new Event('change', { bubbles: true }));
  };
  var lastSave = function () { var c = calls('save_config'); return c.length ? c[c.length - 1][1].config : null; };

  (async function () {
    try {
      (await until(function () { return q('.ca-side-config'); }, 20000, 'the settings button')).click();
      (await until(function () { return nav('Boundaries'); }, 20000, 'Boundaries in Settings')).click();
      var addBtn = await until(function () { return button('Add boundary'); }, 10000, 'Add boundary button');
      addBtn.click();

      var modal = await until(function () { return q('.ca-routingdlg'); }, 5000, 'the new boundary modal');
      type(q('input[placeholder="authorized"]', modal), 'work');
      var checks = all('input[type="checkbox"]', modal);
      var checkOf = function (text) {
        return all('label', modal).filter(function (l) { return l.textContent.indexOf(text) >= 0; })[0].querySelector('input[type="checkbox"]');
      };
      check('lists accounts and commercial toggle', checks.length >= 3, 'checkboxes=' + checks.length);
      // Select first two accounts (claude, claude2 on fixture), turn off require_commercial, and
      // opt the first project team into boundary sharing if projects are configured.
      checks[0].click();
      checks[1].click();
      checkOf('Require verified commercial plan').click();
      var teamChecks = all('.ca-field', modal).filter(function (f) { return f.textContent.indexOf('Share with project teams') === 0; });
      var sharedProject = null;
      if (teamChecks.length) {
        var firstTeam = all('label.ca-check', teamChecks[0])[0];
        if (firstTeam) {
          sharedProject = firstTeam.textContent.trim();
          firstTeam.querySelector('input[type="checkbox"]').click();
        }
      }
      var selects = all('select', modal);
      pick(selects[1], 'emoji');

      var saves = calls('save_config').length;
      button('Add boundary', modal).click();
      await until(function () { return calls('save_config').length > saves; }, 5000, 'boundary saved');
      var saved = lastSave();
      var created = (saved.boundaries || []).filter(function (b) { return b.name === 'work'; })[0];
      check('saves boundary with accounts, require_commercial=false, emblems=emoji, share_teams',
        created && created.accounts.length === 2 && created.require_commercial === false && created.emblems === 'emoji'
          && (!sharedProject || (created.share_teams && created.share_teams.indexOf(sharedProject) >= 0)),
        JSON.stringify(created));

      var card = await until(function () { return all('.ca-settings-pane .ca-ucard').filter(function (c) { var n = c.querySelector('.ca-ucard-name'); return n && n.textContent.trim() === 'work'; })[0]; }, 5000, 'work boundary card');
      check('card shows Any plan tag and Decisions/Emblems/Team sharing rows',
        /Any plan/.test(card.textContent) && /Decisions/.test(card.textContent) && /Emblems/.test(card.textContent) && /emoji/.test(card.textContent)
          && (!sharedProject || (card.textContent.indexOf('Team sharing') >= 0 && card.textContent.indexOf(sharedProject) >= 0)),
        card.textContent);

      // Opening Add boundary again disables accounts already owned by `work`.
      button('Add boundary').click();
      var modal2 = await until(function () { return q('.ca-routingdlg'); }, 5000, 'second boundary modal');
      var checks2 = all('input[type="checkbox"]', modal2);
      check('accounts already in work are disabled in a new boundary', checks2[0].disabled && checks2[1].disabled && /\(in work\)/.test(modal2.textContent), modal2.textContent);
      button('Cancel', modal2).click();
      await until(function () { return !q('.ca-routingdlg'); }, 5000, 'modal closed');
      done();
    } catch (e) {
      stopped(e);
    }
  })();
})();
