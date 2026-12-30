// Has the board's first open PR ask you something itself (`PrItem.asked`), for a screenshot of it
// over the PR's box in the waiting window and its panel, and of its pill in the lists: in the words
// of the agent that reviewed it, or, with `window.__ASKED__` set to `bot` or `preparing` by a line
// before this file, by a bot of yours, or while that bot has it, and to `team` by a teammate's agent. No session waits on you, so the PR is the first that does.
//   PREVIEW_INIT=scripts/preview/pr-asked-init.js PREVIEW_NAME=pr-asked scripts/preview.sh waiting
(function () {
  var real = window.__TAURI_INTERNALS__.invoke;
  var question = function (header, text, options, unchecked) {
    return {
      question: { header: header, question: text, options: options.map(function (o) { return { label: o[0], description: o[1], recommended: !!o[3] }; }) },
      replies: options.map(function (o) { return o[2]; }), unchecked: unchecked, since: Date.now() - 20 * 60e3,
    };
  };
  var QUESTIONS = [
    question('Retry limit', '**How many times should the payment webhook retry?**\n\nThe provider backs off for an hour after the fourth try, so a fifth waits that long before it fails.', [
      ['Three', 'It fails within a minute, and the queue tries again later.', 'Please make it three: the queue tries again later anyway.', true],
      ['Keep five', 'A payment can sit for an hour before anyone hears it failed.', 'Five is right: a late payment is better than a failed one.'],
    ], 'the provider’s limits page, which needs a sign-in.'),
    question('Old webhooks', '**Can the old webhook address go in this release?**\n\nNothing has called it in 30 days.', [
      ['Yes, take it out', 'Nothing here or in the logs uses it.', 'Yes, take the old address out in this release.', true],
      ['Leave it a month', 'If a customer’s own script might still call it.', 'Leave the old address in for another month, then take it out.'],
    ]),
  ];
  var DETAIL = {
    bodyHtml: '<p>Coupon codes at checkout, one to an order. The webhook that takes a payment is shared with refunds, so its retries change for both.</p><p><strong>Two things before this can merge, Gwen:</strong></p><ol><li>The webhook retries five times. The provider’s backoff after the fourth is an hour, and the queue has its own retry at ten minutes. Should it stay at five?</li><li>The old address (<code>/hooks/pay</code>) is still routed. No calls in 30 days that we can see. OK to take it out here?</li></ol>',
    mergeable: null, commits: 3, reviews: [], requested: [], comments: [], files: [], moreFiles: false,
  };
  // What's asked, and what's been put away, as the engine has it.
  window.prAsked = { by: window.__ASKED__ || 'agent', away: [] };
  var ended = function (x) { return x.state === 'merged' || x.state === 'closed'; };
  var called = function (cmd, args) { (window.__calls = window.__calls || []).push([cmd, args]); };
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    if (cmd === 'answer_pr' || cmd === 'settle_pr_questions') {
      called(cmd, args);
      window.prAsked.away = window.prAsked.away.concat(args.questions || Object.keys(args.answers));
      return Promise.resolve(null);
    }
    if (cmd === 'pr_detail') return Promise.resolve(DETAIL);
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.todoQueue = { due: [], ready: [] };
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) { if (s.status === 'needs' || s.status === 'error' || s.status === 'unread') s.status = 'idle'; });
      });
      var by = window.prAsked.by;
      var left = QUESTIONS.filter(function (x) { return window.prAsked.away.indexOf(x.question.question) < 0; });
      var asker = (board.prs || []).filter(function (x) { return !ended(x) && !x.mine; })[0] || (board.prs || [])[0];
      var asked = !left.length && by !== 'bot' ? undefined : { count: QUESTIONS.length, at: Date.now() - 9 * 60e3, questions: by === 'bot' ? [] : left, agent: by === 'bot' || by === 'team' ? undefined : 'Claude Code, opus', from: by === 'team' ? { id: 'm-1', name: 'Release notes, Sam’s bot', project: 'Northwind', text: 'Both change what a customer sees at checkout, so I’d rather not guess.', by: new Date(Date.now() + 2 * 864e5).toLocaleDateString('sv') } : undefined, bot: by === 'agent' || by === 'team' ? undefined : { id: 'b-triage', name: 'Triage', preparing: by === 'preparing' } };
      board.prs = (board.prs || []).map(function (x) {
        if (x !== asker) return Object.assign({}, x, { reviewRequested: false, waitsToMerge: false });
        return Object.assign({}, x, { state: 'open', mine: false, author: 'sam', reviewRequested: true, waitsToMerge: false, snoozedUntil: null, mergedAt: null, closedAt: null, lastReview: null,
          autoReview: { stage: 'posted', head: x.headOid || 'c0ffee1', at: Date.now() - 9 * 60e3, rounds: 1, suggests: 'approve', approves: x.headOid || 'c0ffee1' }, asked: asked });
      });
      board.bots = by !== 'bot' ? [] : [{ id: 'b-triage', slug: 'triage', name: 'Triage', emoji: '🧭', prompt: '', n: 1, waiting: 0, triggers: [], past: [], runs: [], notes: '', createdAt: 1, updatedAt: 1, may: {},
        asks: [{ id: 'ask-1', at: Date.now() - 4 * 60e3, title: 'Two decisions before it merges', text: 'You chose three retries for the orders webhook in October, so I’d go the same way here.', about: [asker.url], questions: QUESTIONS.map(function (x) { return x.question; }) }] }];
      window.askedPr = asker && asker.number;
      return board;
    });
  };
})();
