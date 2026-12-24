// @fixture-run: PREVIEW_INIT=scripts/preview/named-pr-init.js PREVIEW_WAIT=40000 scripts/preview.sh prs '' scripts/preview/named-pr-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/named-pr-init.js PREVIEW_WAIT=40000 scripts/preview.sh prs '' scripts/preview/named-pr-check.js
// There's one view of a PR, the panel PRs opens, and a PR linked in Team shows there: the board's own
// row, one the board doesn't list read from GitHub (NamedPr.tsx), and one GitHub won't show you
// saying so. The list is GitHub's, with no Team of its own.
(async function () {
  function text(el) { return el ? el.textContent.trim() : ''; }
  function row() { return all('.ca-prrow').find(function (r) { return text(r).indexOf(window.namedPr.title) >= 0; }); }
  function title() { return text(q('.ca-prpanel .ca-prinsp-title')); }
  function nav(word) { return all('.ca-side .ca-nav').find(function (b) { return text(q('.ca-nav-label', b)) === word; }); }
  async function follow(id) {
    (await waitFor(function () { return nav('general'); }, 20000, 'the channel')).click();
    (await waitFor('#ca-team-msg-' + id + ' .ca-team-attachment')).click();
  }
  await waitFor(function () { return window.namedPr && row(); }, 20000, 'the list');
  check('the list has no Team of its own', all('.ca-whose button').map(function (t) { return text(t).replace(/\d+$/, ''); }).join() === 'All,Yours,Others');

  (await waitFor(function () { return nav('general'); }, 20000, 'the channel')).click();
  await waitFor(function () { return text(q('#ca-team-msg-listed .ca-team-attachment')).indexOf(window.namedPr.title) >= 0; }, 10000, 'its title on the link');
  check('a linked PR says its title where the board has it', true);
  await follow('listed');
  await waitFor(function () { return title() === window.namedPr.title; });
  check('and opens on its row, in the panel every PR has', row().classList.contains('is-selected') && !!q('.ca-prpanel .ca-prreview-box') && !q('.ca-team-main'));

  await follow('coupons');
  await waitFor(function () { return /Print gift cards/.test(title()) && /percentage or an amount/.test(text(q('.ca-prpanel .ca-prbody'))); }, 10000, 'the one only GitHub has');
  check('one the board doesn’t have opens there too, with GitHub’s description and its box', !!q('.ca-prpanel .ca-prreview-box') && !all('.ca-prrow').some(function (r) { return /Print gift cards/.test(text(r)); }));

  function sides() { return all('.ca-prpanel .ca-prreview-sides button').map(text).join(); }
  check('without what only a listed PR can have: Ask', sides() === '');
  row().dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true, button: 0}));
  await waitFor(function () { return title() === window.namedPr.title; });
  check('which the board’s own has', sides() === 'Review,Ask');

  await follow('site');
  await waitFor(function () { return /won’t show you this PR/.test(text(q('.ca-prpanel'))); }, 10000, 'one GitHub won’t show');
  check('one GitHub won’t show you says so', /#61/.test(text(q('.ca-prpanel .ca-insp-call'))) && /kestrel\/site/.test(text(q('.ca-prpanel .ca-prinsp-meta'))));
  row().dispatchEvent(new MouseEvent('mousedown', {bubbles: true, cancelable: true, button: 0}));
  await waitFor(function () { return title() === window.namedPr.title; });
  check('and a row picked after it shows its own', row().classList.contains('is-selected'));
  done();
})().catch(stopped);
