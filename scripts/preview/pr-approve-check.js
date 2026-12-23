// Checks a PR's panel in the PRs view (PrInspector.tsx): its head has what's commonly done to a PR
// that isn't its box's (PrStrip.tsx: Snooze, Review with and GitHub, each saying its key) and Next,
// through the PRs waiting on your review (useViewQueues.ts); Approve is in the box at its foot
// (PrBox.tsx), and there alone, for an open PR that isn't yours though your
// review wasn't asked for, and approves it; Snooze is dimmed with no review asked; the merge box's
// button is on the first line under its title (MergeBox.tsx); the PR's
// menu has Approve too. An approval GitHub is slow to answer takes what's written out of the box as
// it goes, and is still on its way after another PR was shown and this one again: Approve is
// dimmed, and ⌘⏎ in the box sends no second one; refused while another PR shows, the window says
// why, and what was written is back in the box before what was written since. One that goes
// leaves what was written since alone. Your own PR has no Approve, its box saying why, nor has its menu
// (GitHub doesn't let you approve your own). In each project shown, the latest open PR is
// made someone else's that doesn't ask for your review, and the next your own.
//   PREVIEW_WAIT=60000 scripts/preview.sh prs '' scripts/preview/pr-approve-check.js
(function () {
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  };
  var others = [];
  var yours = [];
  // While `slow`, GitHub answers a review only when the check says (`answer`).
  var slow = false;
  var asked = 0;
  var answer = null;
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'review_pr' && slow) {
      asked += 1;
      return new Promise(function (resolve, reject) { answer = { yes: function () { resolve({ draft: null }); }, no: reject }; });
    }
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var open = board.prs.filter(function (pr) { return pr.state !== 'merged' && pr.state !== 'closed'; });
      board.projects.forEach(function (project) {
        var here = open.filter(function (pr) { return pr.project === project.name; }).sort(function (a, b) { return b.updatedAt - a.updatedAt; });
        if (here[0]) {
          Object.assign(here[0], { state: 'open', mine: false, author: 'ana', reviewRequested: false, snoozedUntil: null });
          others.push('#' + here[0].number);
        }
        if (here[1]) {
          Object.assign(here[1], { state: 'open', mine: true, reviewRequested: false, snoozedUntil: null });
          yours.push('#' + here[1].number);
        }
      });
      board.pinnedPrs = [];
      return board;
    });
  };
  var number = function (row) { return (q('.ca-prrow-num', row) || {}).textContent; };
  var row = function (n) { return all('.ca-prrow').filter(function (r) { return number(r) === n; })[0]; };
  var head = function () { return q('.ca-prpanel > .ca-panelhead'); };
  // The box's: Approve, or Approved once you have, another press being another approval, and
  // Sending… while one is on its way.
  var approve = function () { return all('.ca-prpanel .ca-composer button').filter(function (b) { return /^(Approv|Sending)/.test(b.textContent); })[0]; };
  var shown = function () { return q('.ca-prpanel .ca-insp-call') && q('.ca-prpanel .ca-insp-call').textContent; };
  var buttons = function () { return all('.ca-prpanel .ca-merge-acts > .ca-btn, .ca-prpanel .ca-merge-acts > .ca-split > .ca-btn:first-child'); };
  var merge = function () { return q('.ca-prpanel .ca-merge-acts .ca-merge-main'); };
  var toast = function () { var t = q('.ca-toast:not(.is-busy)'); return t ? t.textContent : ''; };
  var box = function () { return q('.ca-prpanel .ca-prreview-box textarea'); };
  // Writes in the box as typing does, which React hears.
  var write = function (text) {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box(), text);
    box().dispatchEvent(new Event('input', { bubbles: true }));
  };
  var showPr = function (n) {
    press(row(n));
    return until(function () { return shown() === n && !!box(); }, 3000, n + '’s panel');
  };
  var theirs, mineN;

  say('pr approve check: waiting for PR rows');
  until(function () { return q('.ca-prrow'); }, 20000)
    .then(function () {
      theirs = others.filter(row)[0];
      mineN = yours.filter(row)[0];
      if (!theirs) throw new Error('the project shown has no open PR');
      press(row(theirs));
      return until(function () { return shown() === theirs && !!merge() && !!approve(); }, 5000, 'its panel');
    })
    .then(function () {
      var names = actionsIn(head()).map(actionWords);
      check('its head has the PR’s actions but the box’s, and Next', names.join('|') === 'Snooze|Review with|GitHub|Next', names.join(' | '));
      check('each saying its key', actionsIn(head()).every(function (b) { return !!q('kbd', b); }), actionsIn(head()).map(function (b) { return b.textContent; }).join(' | '));
      check('an open PR that isn’t yours has Approve in its box, though your review wasn’t asked for', !approve().disabled, approve().title);
      check('Snooze is dimmed with no review asked', actionIn(head(), 'Snooze').disabled && /nothing to snooze/.test(actionIn(head(), 'Snooze').title), actionIn(head(), 'Snooze').title);
      check('the merge button is under the title, with nothing of the head’s beside it', buttons()[0] === q('.ca-merge-main > .ca-btn') && !buttons().some(function (b) { return /^(Approve|GitHub|Review with…|Snooze…)$/.test(b.textContent); }), buttons().map(function (b) { return b.textContent; }).join(' | '));
      approve().click();
      return until(function () { return sent('review_pr').length === 1; }, 3000, 'the approval');
    })
    .then(function () {
      var r = sent('review_pr')[0];
      check('Approve approves it', r.verdict === 'approve' && '#' + r.number === theirs && r.body === '', JSON.stringify(r));
      return menuOf(row(theirs));
    })
    .then(function (items) {
      check('its menu has Approve', items.indexOf('Approve ' + theirs) >= 0, items.join(' | '));
      // Another PR to show meanwhile: yours, else any other listed.
      var away = mineN || all('.ca-prrow').map(number).filter(function (n) { return n !== theirs; })[0];
      if (!away) return note('one PR listed: no other to show while an approval is on its way');
      slow = true;
      return until(function () { return !approve().disabled; }, 3000, 'Approve after the first approval')
        .then(function () {
          write('Looks good');
          approve().click();
          return until(function () { return asked === 1 && box().value === ''; }, 2000, 'the approval going, out of the box');
        })
        .then(function () {
          check('what’s written leaves the box as the approval goes', true);
          return showPr(away);
        })
        .then(function () { return showPr(theirs); })
        .then(function () {
          check('back on it before GitHub answers, Approve is dimmed: one is on its way', approve().disabled, approve().title);
          box().focus();
          box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', metaKey: true, bubbles: true, cancelable: true }));
          check('and ⌘⏎ in its box sends no second one', asked === 1, String(asked));
          write('And one more thing');
          return showPr(away);
        })
        .then(function () {
          answer.no('GitHub took too long');
          return until(function () { return /^Didn’t approve /.test(toast()); }, 3000, 'the refusal said while another PR shows');
        })
        .then(function () {
          check('refused while another PR shows, the window says why', /GitHub took too long/.test(toast()), toast());
          return showPr(theirs);
        })
        .then(function () {
          check('and what was written is back, before what was written since', box().value === 'Looks good\n\nAnd one more thing', JSON.stringify(box().value));
          check('Approve is there again', !approve().disabled, approve().title);
          approve().click();
          return showPr(away);
        })
        .then(function () { return showPr(theirs); })
        .then(function () {
          write('Later');
          answer.yes();
          return until(function () { return !approve().disabled; }, 3000, 'the approval answered');
        })
        .then(function () {
          check('one that goes leaves what was written since alone', box().value === 'Later' && asked === 2, JSON.stringify(box().value) + ' / ' + asked);
          slow = false;
          write('');
        });
    })
    .then(function () {
      if (!mineN) {
        note('the project shown has one open PR, so none is yours');
        return null;
      }
      press(row(mineN));
      return until(function () { return shown() === mineN && !!merge() && !!box(); }, 5000, 'your PR’s panel').then(function () {
        var says = q('.ca-prpanel .ca-composer').textContent;
        check('your own PR has no Approve, and its box says why', !approve() && /doesn’t let you approve your own/.test(says), says);
        check('its merge button is under its title too', buttons()[0] === q('.ca-merge-main > .ca-btn'), buttons().map(function (b) { return b.textContent; }).join(' | '));
        return menuOf(row(mineN));
      });
    })
    .then(function (items) {
      if (items) check('nor in its menu', !items.some(function (x) { return /^Approve /.test(x); }), items.join(' | '));
    })
    .then(done, stopped);
})();
