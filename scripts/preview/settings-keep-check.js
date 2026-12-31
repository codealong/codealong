// Checks Settings › Automation › Delete old conversations (settings/KeepConversations.tsx): days
// shorter than now show what goes, account by account, and save nothing until you say Delete;
// Cancel leaves it as it was; an account can have days of its own; Never saves as picked.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/settings-keep-check.js
// @fixture-run: PREVIEW_SCHEME=dark scripts/preview.sh sessions '' scripts/preview/settings-keep-check.js
(function () {
  var field = function () {
    return all('.ca-settings-pane .ca-field').filter(function (f) { var s = f.querySelector(':scope > span'); return s && s.textContent === 'Delete old conversations'; })[0];
  };
  var option = function (label) { return all('[role="radio"]', field()).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var on = function () { return q('[role="radio"][aria-checked="true"]', field()).textContent.trim(); };
  var dialog = function () { return q('.ca-keepdlg'); };
  var button = function (label) { return all('button', dialog()).filter(function (b) { return b.textContent.trim() === label; })[0]; };
  var saved = function () { return calls('keep_conversations').map(function (c) { return c[1]; }).filter(function (a) { return !a.dryRun; }); };
  var line = function (account) { return all('.ca-keep-plan > div', dialog()).filter(function (d) { return d.querySelector('dt').firstChild.textContent === account; })[0]; };
  until(function () { return q('.ca-side-config'); }, 20000)
    .then(function (gear) { gear.click(); return until(function () { return all('.ca-settings-nav button').filter(function (b) { return b.textContent.trim() === 'Automation'; })[0]; }, 10000); })
    .then(function (nav) { nav.click(); return until(field, 10000); })
    .then(function () {
      check('it is off until you pick', on() === 'Never', on());
      option('After 30 days').click();
      return until(function () { return dialog() && line('codex'); }, 5000);
    })
    .then(function () {
      check('it says what goes of an account', /4,980 conversations, 2\.0 GB; 3 in use or pinned stay/.test(line('codex').textContent), line('codex').textContent);
      check('and whose stay', /Cursor/.test(q('.ca-keep-kept', dialog()).textContent) && !line('cursor'), q('.ca-keep-kept', dialog()).textContent);
      check('the lines fit the dialog', all('.ca-keep-plan > div', dialog()).every(function (d) { return d.scrollWidth <= d.clientWidth; }));
      check('nothing is saved yet', saved().length === 0);
      button('Cancel').click();
      return until(function () { return !dialog(); }, 5000);
    })
    .then(function () {
      check('Cancel leaves it as it was', on() === 'Never' && saved().length === 0, on());
      option('After 30 days').click();
      return until(function () { return dialog() && line('codex'); }, 5000);
    })
    .then(function () {
      button('Delete old conversations').click();
      return until(function () { return !dialog() && on() === 'After 30 days'; }, 5000, 'the days saved to show');
    })
    .then(function () {
      check('Delete saves the days', saved().length === 1 && saved()[0].days === 30, JSON.stringify(saved()));
      all('button', field()).filter(function (b) { return /^Set by account/.test(b.textContent.trim()); })[0].click();
      return until(function () { return q('.ca-keep-accounts select[aria-label="Delete codex’s old conversations"]'); }, 5000);
    })
    .then(function (select) {
      check('an account goes by everyone’s days until it has its own', select.selectedOptions[0].textContent === 'As above: after 30 days', select.selectedOptions[0].textContent);
      select.value = '90';
      select.dispatchEvent(new Event('change', { bubbles: true }));
      return until(function () { return saved().length === 2; }, 5000);
    })
    .then(function () {
      check('longer days for one account save as picked', !dialog() && saved()[1].daysFor.codex === 90 && saved()[1].days === 30, JSON.stringify(saved()[1]));
      return until(function () { return option('Never'); }, 5000);
    })
    .then(function (never) { never.click(); return until(function () { return on() === 'Never'; }, 5000); })
    .then(function () { check('Never saves as picked', !dialog() && saved().length === 3 && saved()[2].days === 0, JSON.stringify(saved()[2])); })
    .then(done)
    .catch(stopped);
})();
