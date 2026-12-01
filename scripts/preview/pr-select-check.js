// Checks that what a PR's panel has to read can be selected and copied, as a page's words can,
// while the window around it can't (base.css): its description, as GitHub renders it; a diff's
// code, without the numbers and signs beside it, and side by side only the side the selection
// began on (PrFiles.tsx `Patch`), a press on the other side letting go of what was selected and
// a right-click or a Shift-click changing nothing; and what a reviewer wrote, with the lines it's on, a comment
// shortened or resolved as well, but its Show all.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh prs '' scripts/preview/pr-select-check.js
(function () {
  ['codealong.diffLayout', 'codealong.diffWrap', 'codealong.prPanelMax', 'codealong.prDetailsOpen'].forEach(function (k) { localStorage.removeItem(k); });
  // No digits in the code, so a number beside it shows if it's selected with it.
  var FILES = [{ path: 'src/send.rs', status: 'modified', additions: 1, deletions: 1, patch: '@@ -10,3 +10,3 @@ pub fn send() {\n route.ready();\n-route.send(text)\n+retry(three, || route.post(text))\n done()' }];
  var COMMENT = { id: 'c1', author: 'reviewer-two', body: 'Give up at once when the tab is gone.', at: Date.now() - 3600e3, url: 'https://github.com/example/widgets/pull/13#discussion_r1', path: 'src/send.rs', line: 11, resolved: false, mine: false };
  // Longer than the Reviews tab shows whole (prReviews.ts LONG_TEXT), and one resolved.
  var LONG = { id: 'c2', author: 'reviewer-two', body: 'Wait for the tab. ' + Array(60).join('Then try again. '), at: Date.now() - 7200e3, url: 'https://github.com/example/widgets/pull/13#issuecomment-2', path: null, resolved: false, mine: false };
  var RESOLVED = { id: 'c3', author: 'reviewer-two', body: 'Name the route.', at: Date.now() - 9000e3, url: 'https://github.com/example/widgets/pull/13#discussion_r3', path: 'src/send.rs', line: 10, resolved: true, mine: false };
  var DETAIL = { bodyHtml: '<p>Retries the send with <code>retry(three, send)</code> until it lands.</p>', mergeable: null, commits: 2, reviews: [{ author: 'reviewer-two', state: 'COMMENTED', at: Date.now() - 3600e3 }], requested: [], comments: [COMMENT, LONG, RESOLVED], files: FILES, moreFiles: false };
  var pr = null;
  mockInvoke({
    pr_detail: DETAIL,
    get_board: function (args, next) {
      return next().then(function (board) {
        // The first PR, updated now so it's listed first, with no agent's review to open on.
        board.prs = (board.prs || []).map(function (x, i) {
          if (i > 0) return x;
          pr = Object.assign({}, x, { state: 'open', updatedAt: Date.now(), changedFiles: FILES.length, autoReview: undefined });
          return pr;
        });
        return board;
      });
    },
  });
  var click = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
  };
  var tab = function (name) { return all('.ca-prinsp .ca-tab').filter(function (t) { return t.firstChild && t.firstChild.textContent === name; })[0]; };
  // Where a drag across the diff begins: a press on that line's code.
  var downOn = function (el, button, shift) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: button || 0, shiftKey: !!shift })); };
  // Selects everything in `el` and leaves it selected, as a drag that ended there does.
  var keep = function (el) {
    var range = document.createRange();
    range.selectNodeContents(el);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
  };

  say('pr select check: waiting for the PR');
  until(function () { return pr && all('.ca-prrow').filter(function (r) { return r.textContent.indexOf('#' + pr.number) >= 0; })[0]; }, 20000, 'the PR’s row')
    .then(function (row) {
      click(row);
      return until(function () { return tab('Description'); }, 5000, 'the Description tab');
    })
    .then(function (t) {
      if (t.getAttribute('aria-selected') !== 'true') t.click();
      return until(function () { return q('.ca-prbody'); }, 5000, 'the description');
    })
    .then(function (body) {
      var said = selectedIn(body).trim();
      check('its description can be selected', said === 'Retries the send with retry(three, send) until it lands.', JSON.stringify(said));
      check('its title and tabs can’t, as the rest of the window can’t', selectedIn(q('.ca-prinsp-title')) === '' && selectedIn(q('.ca-prtabs')) === '', JSON.stringify(selectedIn(q('.ca-prinsp-title')) + selectedIn(q('.ca-prtabs'))));
      tab('Changes').click();
      return until(function () { return q('.ca-prfile-head'); }, 5000, 'the file');
    })
    .then(function (head) {
      click(head);
      return until(function () { return q('.ca-patch.is-unified'); }, 3000, 'its diff');
    })
    .then(function (patch) {
      var gone = selectedIn(q('.ca-patch-row.is-del', patch)).trim();
      check('a diff’s lines can be selected, without their numbers and signs', gone === 'route.send(text)', JSON.stringify(gone));
      var lines = selectedIn(patch);
      check('across its lines too', /route\.ready\(\);\s*route\.send\(text\)\s*retry\(three, \|\| route\.post\(text\)\)\s*done\(\)/.test(lines) && !/^\s*1[01]/m.test(lines), JSON.stringify(lines));
      key(document.body, { key: 'F', code: 'KeyF', metaKey: true, shiftKey: true });
      return until(function () { return q('.ca-prfiles-view [aria-label="Split"]'); }, 3000, 'Split, with the panel taking the window');
    })
    .then(function (split) {
      click(split);
      return until(function () { return q('.ca-patch.is-split'); }, 3000, 'the diff side by side');
    })
    .then(function (patch) {
      var halves = all('.ca-patch-row.is-change .ca-patch-half', patch);
      downOn(q('.ca-patch-code', halves[1]));
      var after = selectedIn(patch);
      check('side by side, a selection begun on the side after holds that side’s code', after.indexOf('route.post(text)') >= 0 && after.indexOf('route.send(text)') < 0 && after.split('route.ready();').length === 2, JSON.stringify(after));
      downOn(q('.ca-patch-code', halves[0]));
      var before = selectedIn(patch);
      check('and one begun on the side before, that side’s', before.indexOf('route.send(text)') >= 0 && before.indexOf('route.post(text)') < 0 && before.split('route.ready();').length === 2, JSON.stringify(before));
      keep(patch);
      downOn(q('.ca-patch-code', halves[0]));
      check('a press on the same side keeps what’s selected, for a double-click', getSelection().toString().indexOf('route.send(text)') >= 0 && patch.dataset.from === 'before', JSON.stringify(getSelection().toString()));
      downOn(q('.ca-patch-code', halves[1]), 2);
      check('a right-click on the other side changes nothing', getSelection().toString().indexOf('route.send(text)') >= 0 && patch.dataset.from === 'before', patch.dataset.from + ' ' + JSON.stringify(getSelection().toString()));
      downOn(q('.ca-patch-code', halves[1]), 0, true);
      downOn(q('.ca-patch-row.is-hunk .ca-patch-across', patch), 0, true);
      check('nor a Shift-click there or on a hunk’s header, which takes the selection on, on its side', getSelection().toString().indexOf('route.send(text)') >= 0 && patch.dataset.from === 'before', patch.dataset.from + ' ' + JSON.stringify(getSelection().toString()));
      downOn(q('.ca-patch-code', halves[1]));
      check('a press on the other side lets go of what was selected, so it begins a selection there', getSelection().toString() === '' && patch.dataset.from === 'after', patch.dataset.from + ' ' + JSON.stringify(getSelection().toString()));
      downOn(q('.ca-patch-row.is-hunk .ca-patch-across', patch));
      var both = selectedIn(patch);
      check('one begun on a hunk’s header, both', both.indexOf('route.send(text)') >= 0 && both.indexOf('route.post(text)') >= 0, JSON.stringify(both));
      key(document.body, { key: 'F', code: 'KeyF', metaKey: true, shiftKey: true });
      tab('Reviews').click();
      return until(function () { return q('.ca-prsaid-text'); }, 5000, 'what the reviewer wrote');
    })
    .then(function (text) {
      var said = selectedIn(text).trim();
      check('what a reviewer wrote can be selected', said === 'Give up at once when the tab is gone.', JSON.stringify(said));
      var on = selectedIn(q('.ca-prsaid .ca-agentrev-code'));
      check('and the lines it’s on, without their numbers', /route\.send\(text\)/.test(on) && !/\d/.test(on), JSON.stringify(on));
      var shorts = all('.ca-prsaid-short').map(function (p) { return selectedIn(p).trim(); });
      check('one shortened can be selected, all but its Show all', shorts.length === 2 && shorts[0].indexOf('Wait for the tab.') === 0 && shorts[0].indexOf('Show all') < 0, JSON.stringify(shorts));
      check('and one resolved', shorts[1] === 'Name the route.', JSON.stringify(shorts[1]));
    })
    .then(done, stopped);
})();
