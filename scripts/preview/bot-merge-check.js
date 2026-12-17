// Checks a bot's ask whose choice merges a PR (BotMergeChoice.tsx in BotAsk.tsx's tray): the merge
// is a card of its own, apart from the plain choices, saying in Codealong's words what it merges
// (title, repo and number, the commit, the method) under the bot's label for it; its button alone
// asks the engine to merge (`bot_merge`, with the head it showed), never Answer; a refusal says why
// on the card and leaves its button to try again; a merge says what came of it in its place.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-merge-check.js
(function () {
  window.__BOTS__ = { merging: true };
  localStorage.setItem('codealong.project', 'All projects');
  var HEAD = '4c1d9e2a7b3f5c8d0e1f2a3b4c5d6e7f8091a2b3';
  var refuse = true;
  mockInvoke({
    merge_box: function () {
      return { id: 'PR_61', title: 'Rotate the staging API keys', head: HEAD, branch: 'rotate-staging-keys', state: 'OPEN', draft: false, mergeable: 'MERGEABLE', mergeState: 'CLEAN', reviewDecision: 'APPROVED', canMerge: true, methods: ['squash'], defaultMethod: 'squash', mergeText: { title: '', body: '' }, squashText: { title: '', body: '' }, emails: [], defaultEmail: null, canReady: false, canBypass: false, canAuto: false, canStopAuto: false, auto: null, canUpdateBranch: false, queue: false, queued: null, deletesBranch: true, branchRef: null, mergedBy: null };
    },
    bot_merge: function () {
      if (refuse) return Promise.reject(new Error('#61 still needs an approving review. Nothing was merged.'));
      return { message: 'Merged #61 as 9f8e7d6.', repo: 'northwind/api', number: 61, merged: true, queued: false, commit: '9f8e7d6c5b' };
    },
  });
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  say('bot merge check: waiting for Sessions');
  until(function () { return q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'); }, 20000, 'the bot’s session’s row')
    .then(function (row) {
      press(row);
      return until(function () { return q('.ca-botask-tray .ca-botmerge-go'); }, 5000, 'the merge’s own button in the ask’s tray');
    })
    .then(function (go) {
      var card = q('.ca-botmerge');
      check('the merge says the bot’s label for it, apart from the plain choices', (q('.ca-botmerge-option', card) || {}).textContent === 'Merge now' && all('.ca-question-choice').every(function (c) { return !/Merge now/.test(c.textContent); }), all('.ca-question-choice').map(function (c) { return c.textContent; }).join(' | '));
      check('it says in Codealong’s words what it merges', (q('.ca-botmerge-title', card) || {}).textContent === 'Rotate the staging API keys' && (q('.ca-botmerge-what', card) || {}).textContent === 'northwind/api#61 at 4c1d9e2 · Squash and merge', card.textContent);
      check('its button names the method and the PR', go.textContent === 'Squash and merge #61', go.textContent);
      var style = getComputedStyle(card);
      check('it looks apart from a plain choice: a rule of its own at its left', style.borderLeftWidth === '3px', style.borderLeftWidth);
      // Answer never sends it: with no plain choice picked, Answer waits.
      var answer = all('.ca-composer-foot button', q('.ca-botask-tray')).filter(function (b) { return /Answer/.test(b.textContent); })[0];
      check('Answer waits for a plain choice', answer && answer.disabled, answer ? String(answer.disabled) : 'missing');
      go.click();
      return until(function () { return q('.ca-botmerge-note.is-error'); }, 3000, 'the refusal on the card');
    })
    .then(function (note) {
      check('a refusal says why on the card', /still needs an approving review/.test(note.textContent), note.textContent);
      check('the merge was asked for with the head the card showed', sent('bot_merge').length === 1 && sent('bot_merge')[0].head === HEAD && sent('bot_merge')[0].bot === 'b-sec' && sent('bot_merge')[0].ask === 'ask-merge', JSON.stringify(sent('bot_merge')));
      var go = q('.ca-botmerge-go');
      check('its button stays, to try again', go && !go.disabled, go ? 'disabled' : 'missing');
      refuse = false;
      go.click();
      return until(function () { return q('.ca-botmerge.is-done'); }, 3000, 'the merge done');
    })
    .then(function (card) {
      check('a merge says what came of it in place of its button', /Merged #61 as 9f8e7d6/.test(card.textContent) && !q('.ca-botmerge-go'), card.textContent);
      check('no answer was sent for it', sent('bot_op').length === 0, JSON.stringify(sent('bot_op')));
      done();
    })
    .catch(stopped);
})();
