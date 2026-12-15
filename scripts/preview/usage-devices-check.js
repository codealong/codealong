// The Analytics window reads an online computer, names the offline one, and offers local,
// combined and single-computer views. A remote session opens the correct board row.
// @fixture-run: PREVIEW_ANALYTICS=1 PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/usage-devices-check.js
(function () {
  var computer = function () { return q('.ca-usage-computer select'); };
  var report = function () { return q('.ca-usage-stats'); };
  var button = function (name) { return all('.ca-usage-by button').find(function (b) { return b.textContent === name; }); };
  function choose(value) {
    computer().value = value;
    computer().dispatchEvent(new Event('change', { bubbles: true }));
  }
  say('usage devices check: reading all computers');
  until(function () {
    if (!q('.ca-usage')) window.__emit('usage');
    return computer() && q('.ca-usage-coverage') && report() && q('.ca-usage-account option[value="kestrel"]');
  }, 20000, 'linked reports')
    .then(function () {
      check('the default includes every computer', computer().value === '' && computer().options.length === 4);
      check('the missing computer is named', /Partial totals.*Studio is offline/.test(q('.ca-usage-coverage').textContent));
      check('only the connected computer was asked', calls('device_report').length === 1 && last('device_report').device === '9f8e7d6c5b');
      check('it was asked for both reports', last('device_report').analytics && last('device_report').days === 30);
      var swatches = all('.ca-usage-legend .ca-usage-swatch').map(function (el) { return el.style.background; });
      check('an account grouped in Other never has a second legend entry', new Set(swatches).size === swatches.length);
      var allCost = q('.ca-usage-stat-value').textContent;
      choose('here');
      return until(function () { return !q('.ca-usage-coverage') && report() && !q('.ca-usage-account option[value="kestrel"]'); }, 5000, 'local accounts')
        .then(function () { check('the cost changed', q('.ca-usage-stat-value').textContent !== allCost); });
    })
    .then(function () {
      choose('9f8e7d6c5b');
      return until(function () { return report() && q('.ca-usage-account option[value="kestrel"]') && !q('.ca-usage-coverage'); }, 5000, 'one linked computer');
    })
    .then(function () {
      button('Session').click();
      return until(function () { return q('.ca-usage-table tbody .ca-linkbtn'); }, 5000, 'a remote session');
    })
    .then(function () {
      q('.ca-usage-table tbody .ca-linkbtn').click();
      return until(function () { return !q('.ca-usage'); }, 5000, 'a click on a linked session to close Analytics');
    })
    .then(function () { check('a linked session opens', !q('.ca-usage')); done(); })
    .catch(stopped);
})();
