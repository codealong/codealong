// Checks a held Resume & send card on a stopped session (wakeask.rs, SessionApproval.tsx):
// renders the sender link, prose body, resume-place footer note, Resume & send + Deny buttons
// (no Always), escalation warning when the target skips permission prompts, extra held messages
// in `.ca-held`, and invokes `session_answer` with `allow` on click. So does the card of a message
// held on its sender to let out of a boundary, for a session that has stopped (letout.rs): it says
// it resumes that session, and has Resume & send for Send.
// @fixture-run: PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/wake-approval-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  localStorage.removeItem('codealong.sessionPanelMax');
  var targetKey = 'claude:claude2:forms-wake';
  var pendingSpec = {
    id: 'wake-hero',
    label: 'Resume & send from “Redo the home page\'s hero”',
    input: 'Production now runs `a9f4de8c5`; rebuild the contact-form launcher against it before Tuesday\'s sitting.',
    cannot: null,
    message: true,
    fromKey: 'claude:claude:kestrel-hero',
    wake: { place: 'in the background', escalates: false },
    held: [],
  };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'session_pending' && (args || {}).key === targetKey) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve(pendingSpec);
    }
    if (cmd === 'session_answer' && (args || {}).key === targetKey) {
      window.__calls.push([cmd, args, options]);
      return Promise.resolve('Resumed “Rebuild the contact launcher” in the background.');
    }
    return real(cmd, args, options);
  };

  var rowEl = function () { return all('[id^="row-"]').find(function (r) { return r.id.endsWith('::' + targetKey); }); };
  var panel = function () { return q('.ca-sessinsp'); };
  var card = function () { return q('.ca-composer.is-approval', panel()); };
  var buttons = function () { return all('.ca-composer-foot button', card()); };

  // Shows the card `spec` in place of the one there, by opening the row again.
  var reopen = function (spec, shows, what) {
    pendingSpec = spec;
    var other = all('[id^="row-"]').find(function (r) { return r !== rowEl(); });
    other.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    return wait(250).then(function () {
      rowEl().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      return until(function () { return card() && shows.test(card().textContent); }, 5000, what);
    });
  };

  say('wake-approval check: waiting for forms-wake row');
  until(function () { return rowEl(); }, 20000)
    .then(function () {
      rowEl().dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      return until(function () { return card() && /Resume & send/.test(card().textContent); }, 5000, 'Resume & send card');
    })
    .then(function () { return wait(250); })
    .then(function () {
      var head = q('.ca-approval-head', card());
      var plan = q('.ca-approval-plan', card());
      var note = q('.ca-composer-note', card());
      var labels = buttons().map(function (b) { return b.textContent.trim(); });
      check('head names sender as link', !!q('button, a', head) && /Redo the home page's hero/.test(head.textContent), head ? head.textContent : 'none');
      check('body renders message prose', !!plan && /a9f4de8c5/.test(plan.textContent), plan ? plan.textContent : 'none');
      check('footer says stopped and resume place', !!note && /It isn’t running\. Resumes in the background/.test(note.textContent), note ? note.textContent : 'none');
      check('footer is not styled as error for non-escalating wake', !!note && !note.classList.contains('is-error'), note ? note.className : 'none');
      check('offers Resume & send and Deny without Always', labels.some(function (l) { return /Resume & send/.test(l); }) && labels.some(function (l) { return /Deny/.test(l); }) && !labels.some(function (l) { return /Always/.test(l); }), labels.join(', '));

      return reopen({
        id: 'letout-1',
        label: 'Resume & send to “Redo the home page\'s hero” · leaves northwind',
        input: 'The contact form posts to `/api/contact` now.',
        cannot: null,
        leaves: { key: 'claude:claude:kestrel-hero', title: 'Redo the home page\'s hero', group: 'northwind', wake: { place: 'in the background', escalates: false } },
      }, /leaves northwind/, 'card of a message leaving a boundary');
    })
    .then(function () { return wait(250); })
    .then(function () {
      var head = q('.ca-approval-head', card());
      var note = q('.ca-composer-note', card());
      var labels = buttons().map(function (b) { return b.textContent.trim(); });
      check('one leaving a boundary names the stopped session as a link', !!q('button, a', head) && /Resume & send to .*Redo the home page's hero/.test(head.textContent), head ? head.textContent : 'none');
      check('says it isn’t running, and where it resumes', !!note && /It isn’t running\. Resumes in the background/.test(note.textContent) && !note.classList.contains('is-error'), note ? note.textContent : 'none');
      check('has Resume & send in Send’s place', labels.length === 2 && /Deny/.test(labels[0]) && /Resume & send/.test(labels[1]), labels.join(', '));

      // Switch to escalated wake with a second queued held message.
      return reopen({
        id: 'wake-esc',
        label: 'Resume & send from “Redo the home page\'s hero” · skips permission prompts',
        input: 'Rebuild against `a9f4de8c5` today.',
        cannot: null,
        message: true,
        fromKey: 'claude:claude:kestrel-hero',
        wake: { place: 'in Codealong', escalates: true },
        held: [{ id: 'wake-2', from: 'Review the invoice export', fromKey: 'codex:codex:invoice-review', text: 'Second note waiting behind it.', at: Date.now() - 120000 }],
      }, /skips permission prompts/, 'escalated wake card');
    })
    .then(function () { return wait(250); })
    .then(function () {
      var note = q('.ca-composer-note', card());
      var held = q('.ca-held', card());
      check('escalated wake warns in error style', !!note && note.classList.contains('is-error') && /Resumes in Codealong/.test(note.textContent), note ? note.textContent : 'none');
      check('extra held wake renders in held strip', !!held && /Second note waiting behind it/.test(held.textContent), held ? held.textContent : 'none');

      var resumeBtn = buttons().find(function (b) { return /Resume & send/.test(b.textContent); });
      resumeBtn.click();
      return until(function () { return calls('session_answer').length > 0; }, 3000, 'session_answer call');
    })
    .then(function () {
      var call = calls('session_answer').at(-1);
      var args = (call && call[1]) || {};
      check('clicking Resume & send calls session_answer allow on wake-esc', args.key === targetKey && args.id === 'wake-esc' && args.answer === 'allow', JSON.stringify(args));
      done();
    })
    .catch(function (e) { stopped(e); });
})();
