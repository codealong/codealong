// Checks what a bot keeps watch over, in its settings (BotDialog.tsx, useBotWatch.ts;
// orchestrators.ts `watchChoices`, `keepWatch`): a bot that keeps watch over nothing says so, and
// offers All projects and each of your projects but Elsewhere; picked and saved, the project's
// watch wakes that bot (`orchestrate` with its id). A new bot with no standing prompt that's picked
// a watch is filled in as an orchestrator (calls.rs `bot_template`): its name, a compass, the
// prompt, and leave only to read, tag and suggest, and picked again, what was filled in follows;
// made, its watch follows it by the id it was given. One whose prompt is written already keeps its
// name and prompt.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-watch-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  var dialog = function () { return q('.ca-botdlg'); };
  var watchSelect = function () { return q('select[aria-label="What it keeps watch over"]', dialog()); };
  var options = function () { return all('option', watchSelect()).map(function (o) { return { id: o.value, label: o.textContent }; }); };
  var buttonOf = function (text) { return all('button', dialog()).filter(function (b) { return b.textContent.trim() === text; })[0]; };
  var saves = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'save' || o.op === 'make'; }).map(function (o) { return o.bot; }); };
  var watches = function () { return sent('schedule_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'orchestrate'; }); };
  var pick = function (value) {
    var sel = watchSelect();
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(sel, value);
    sel.dispatchEvent(new Event('change', { bubbles: true }));
  };
  var write = function (el, text, Proto) {
    Object.getOwnPropertyDescriptor(Proto.prototype, 'value').set.call(el, text);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  var shows = function () { var e = q('.ca-botdlg-face .ca-emblem', dialog()); return e ? e.textContent : ''; };
  // A new bot's box asks what it should do; one there is has its standing prompt.
  var prompt = function () { return q('textarea[aria-label="Its standing prompt"], textarea[aria-label="What it should take care of"]', dialog()); };
  var project;
  say('bot watch check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::bot:b-rel"]'); }, 20000, 'Release captain’s row')
    .then(function (row) {
      rightClick(row);
      return wait(100);
    })
    .then(function () {
      menuItem('Edit bot…')();
      return until(function () { return dialog() && watchSelect(); }, 5000, 'its settings, with what it keeps watch over');
    })
    .then(function () {
      var opts = options();
      check('it keeps watch over nothing, as it says', watchSelect().value === '' && opts[0].label === 'Keeps watch over no project', JSON.stringify(opts));
      check('All projects is offered, then each project of yours', opts[1] && opts[1].id === 'All projects' && opts.length > 2, JSON.stringify(opts));
      check('never Elsewhere', !opts.some(function (o) { return /Elsewhere/.test(o.label); }), JSON.stringify(opts));
      project = opts[2].id;
      pick(project);
      buttonOf('Save').click();
      return until(function () { return saves().length === 1 && watches().length === 1 && !dialog(); }, 5000, 'saved, with its watch');
    })
    .then(function () {
      var w = watches()[0];
      check('the project’s watch wakes it', w.project === project && w.bot === 'b-rel', JSON.stringify(w));
      check('nothing removed', !sent('schedule_op').some(function (a) { return a.op.op === 'remove'; }), JSON.stringify(sent('schedule_op')));
      q('.ca-side-newbot').click();
      return until(function () { return dialog() && watchSelect(); }, 5000, 'a new bot’s settings');
    })
    .then(function () {
      pick(project);
      return until(function () { return q('input.ca-botdlg-name', dialog()).value === project + ' orchestrator'; }, 5000, 'filled in for ' + project);
    })
    .then(function () {
      // Picked again before it's made: what was filled in follows.
      pick('All projects');
      return until(function () { return q('input.ca-botdlg-name', dialog()).value === 'Orchestrator' && /for All projects/.test(prompt().value); }, 5000, 'filled in again for All projects');
    })
    .then(function () {
      check('asked for each it was picked for', sent('bot_template').length === 2 && sent('bot_template')[1].project === null, JSON.stringify(sent('bot_template')));
      check('it wears a compass', shows() === '🧭', shows());
      buttonOf('Make bot').click();
      return until(function () { return saves().length === 2 && watches().length === 2 && !dialog(); }, 5000, 'made, with its watch');
    })
    .then(function () {
      var b = saves()[1];
      check('made as the template has it', b.name === 'Orchestrator' && b.emoji === '🧭' && /orchestrate\.md/.test(b.prompt) && b.folder === '' && !b.may.send && !b.may.start, JSON.stringify(b));
      var w = watches()[1];
      check('its watch follows it by the id it was given', w.project === null && w.bot === 'b-new', JSON.stringify(w));
      q('.ca-side-newbot').click();
      return until(function () { return dialog() && watchSelect(); }, 5000, 'another new bot’s settings');
    })
    .then(function () {
      write(q('input.ca-botdlg-name', dialog()), 'Kestrel lookout', HTMLInputElement);
      prompt().focus();
      write(prompt(), 'Watch Kestrel’s deploys and say what broke.', HTMLTextAreaElement);
      prompt().blur();
      return wait(100);
    })
    .then(function () {
      pick(project);
      return until(function () { return sent('bot_template').length === 3; }, 5000, 'the template asked for').then(function () { return wait(300); });
    })
    .then(function () {
      check('one written already keeps its name and prompt', q('input.ca-botdlg-name', dialog()).value === 'Kestrel lookout' && prompt().value === 'Watch Kestrel’s deploys and say what broke.', q('input.ca-botdlg-name', dialog()).value + ' | ' + prompt().value);
      buttonOf('Cancel').click();
      return until(function () { return !dialog(); }, 3000, 'put away');
    })
    .then(done, stopped);
})();
