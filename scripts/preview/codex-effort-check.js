// Checks that a Codex account offers its own effort levels in the quick panel's agent menu
// (start.ts `startChoice`, StartControls.tsx `EffortFoot`): with one of its models chosen, the
// row under the models runs only the levels that model supports (including Persistent where
// supported), fits the menu without overflowing, and doesn't say Codex picks its own; → steps to
// the model's top level, the chip says it, and a start in the Codex app asks for the model and
// level. When another Codex model has a narrower effort list (e.g. without Persistent), picking
// it narrows the effort row too.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/codex-effort-check.js
// It needs a Codex account that lists models (one Codex has run in); without one it's noted.
(function () {
  localStorage.setItem('codealong.quick.project', 'All projects');
  var agentChip = function () { return document.querySelector('.ca-quick-agent .ca-quick-chip'); };
  var filter = function () { return document.querySelector('.ca-picker-filter'); };
  var options = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-picker-opt')); };
  var foot = function () { return document.querySelector('.ca-picker-foot'); };
  var levels = function () { return Array.prototype.slice.call(document.querySelectorAll('.ca-picker-foot [role="radio"], .ca-picker-foot button')).map(function (b) { return b.textContent; }); };
  var effortOn = function () { var b = document.querySelector('.ca-picker-foot [aria-checked="true"]'); return b ? b.textContent : null; };
  var codex = null;
  var model = null;
  var narrower = null;
  var expected = [];

  function modelEfforts(acct, m) {
    if (!m || !m.efforts || m.efforts.length === 0) return acct.efforts;
    var filtered = acct.efforts.filter(function (e) { return m.efforts.indexOf(e.id) >= 0; });
    return filtered.length > 0 ? filtered : acct.efforts;
  }

  function pickModelOption(m) {
    key(window, { key: 'l', metaKey: true });
    return until(function () { return options().length > 0; }, 2000).then(function () {
      var opt = options().find(function (o) { return o.textContent.indexOf(m.label) === 0; });
      check('model can be picked: ' + m.label, !!opt && !opt.disabled, m.label);
      opt.click();
      return until(function () { return agentChip().textContent.indexOf(m.label) >= 0; }, 3000);
    });
  }

  say('codex effort check: waiting for the panel');
  fetch('./start-options.json')
    .then(function (r) { return r.json(); })
    .then(function (o) {
      codex = o.accounts.find(function (a) { return a.harness === 'codex' && (a.models || []).length > 0 && (a.efforts || []).length > 0 && a.places.length > 0; });
      return until(function () { return calls('quick_ready').length > 0 && !!agentChip() && !agentChip().disabled; }, 30000);
    })
    .then(function () {
      if (!codex) {
        note('no Codex account lists models here: nothing to check');
        return null;
      }
      // Prefer a model that supports Persistent (the fixture's GPT-5.5), else the one with the most levels.
      model = codex.models.find(function (m) {
        var eff = modelEfforts(codex, m);
        return eff.some(function (e) { return e.id === 'persistent'; });
      }) || codex.models[0];
      expected = modelEfforts(codex, model);
      narrower = codex.models.find(function (m) {
        return m.id !== model.id && modelEfforts(codex, m).length < expected.length;
      }) || null;
      return narrower ? pickModelOption(narrower) : true;
    })
    .then(function (go) {
      if (go === null || !narrower) return go;
      key(window, { key: 'l', metaKey: true });
      return until(function () { return !!foot(); }, 2000).then(function () {
        var shown = levels();
        var narrowWant = modelEfforts(codex, narrower).map(function (e) { return e.label; });
        var hidden = expected.filter(function (e) { return narrowWant.indexOf(e.label) < 0; }).map(function (e) { return e.label; });
        check('a narrower model hides unsupported efforts', narrowWant.every(function (l) { return shown.indexOf(l) >= 0; }) && hidden.every(function (l) { return shown.indexOf(l) < 0; }), shown.join(' | '));
        key(filter(), { key: 'Escape' });
        return until(function () { return !filter(); }, 2000);
      });
    })
    .then(function (go) {
      if (go === null) return null;
      return pickModelOption(model);
    })
    .then(function (go) {
      if (go === null) return null;
      key(window, { key: 'l', metaKey: true });
      return until(function () { return !!foot(); }, 2000).then(function () {
        var shown = levels();
        var hasDefault = shown.some(function (l) { return l === 'Default' || /^Default \(.+\)$/.test(l); });
        var want = expected.map(function (e) { return e.label; });
        check('the effort row runs Default, then the model’s own levels', hasDefault && want.every(function (l) { return shown.indexOf(l) >= 0; }) && shown.indexOf('Ultra') >= 0, shown.join(' | '));
        var f = foot();
        check('the row fits the menu', f.scrollWidth <= f.clientWidth + 1 && f.getBoundingClientRect().right <= document.querySelector('.ca-picker').getBoundingClientRect().right + 1, f.scrollWidth + ' in ' + f.clientWidth);
        check('it doesn’t say Codex picks its own', f.textContent.indexOf('picks its own') < 0, f.textContent);
        for (var i = 0; i < expected.length + 2; i++) key(filter(), { key: 'ArrowRight' });
        return wait(100);
      });
    })
    .then(function (go) {
      if (go === null) return null;
      var top = expected[expected.length - 1];
      check('→ steps up to ' + top.label + ' and stops there', effortOn() === top.label, effortOn());
      key(filter(), { key: 'Enter' });
      return until(function () { return !filter(); }, 2000).then(function () {
        var chipRe = top.id === 'persistent' ? /Persistent(?! effort)/ : new RegExp(top.label + ' effort');
        check('the chip says it', chipRe.test(agentChip().textContent), agentChip().textContent);
        var box = document.querySelector('.ca-quick-input textarea');
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, 'Say hello');
        box.dispatchEvent(new Event('input', { bubbles: true }));
        return wait(200);
      });
    })
    .then(function (go) {
      if (go === null) return null;
      key(window, { key: 'Enter', metaKey: true });
      return until(function () { return calls('start_from_quick').length > 0; }, 3000).then(function () {
        var top = expected[expected.length - 1];
        var spec = calls('start_from_quick')[0][1].spec;
        // Its default's line is the account's own model, which a start asks for by asking for none.
        var asks = model.id === codex.defaultModel ? null : model.id;
        check('the start asks for the model and ' + top.label, spec.account === codex.name && spec.model === asks && spec.effort === top.id, JSON.stringify({ account: spec.account, model: spec.model, effort: spec.effort, place: spec.place }));
      });
    })
    .then(done)
    .catch(stopped);
})();
