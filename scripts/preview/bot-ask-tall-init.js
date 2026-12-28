// Shows Security obligations asking you something with more to read than its card has room for: its
// own words over the question, a long question with choices that say a lot, two more asks queued
// under it, and a message that waits for its turn to end between the conversation and the card
// (questions-drag-check.js drags it taller).
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/bot-ask-tall-init.js PREVIEW_NAME=bot-ask-tall scripts/preview.sh sessions
(function () {
  window.__BOTS__ = { started: true, asking: true, waiting: true };
  localStorage.setItem('codealong.project', 'All projects');
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var bot = (board.bots || []).filter(function (b) { return b.id === 'b-sec'; })[0];
      if (!bot || !bot.asks || bot.asks.length !== 2) return board;
      var first = bot.asks[0];
      first.title = 'Sign-in links: how long they last, and where they open';
      first.text = 'Sign-in links go out by mail to anyone who asks for one on the storefront. Shoppers on slow mail say theirs has run out by the time it comes, and support answers about ten of those a week.\n\nBoth answers go into the same pull request. Nothing changes for links already sent.';
      first.questions = [
        {
          question: 'Do links last an hour instead of ten minutes? Mail to two of the larger providers took over ten minutes on four days last month, and each of those days doubled the messages to support about signing in.\n\nA link still works once, and asking for another still ends the one before it. A longer one is open to whoever can read that mailbox for the rest of the hour, which is why it was ten minutes to begin with.',
          header: 'How long',
          options: [
            { label: 'An hour', description: 'What most storefronts give theirs. The mail says when it runs out, and the page of one that has offers to send another.', recommended: true },
            { label: 'Half an hour', description: 'Long enough for three of those four days, with half the time a link is open.' },
            { label: 'Keep ten minutes', description: 'The page of one that has run out offers to send another, which is most of what support does by hand today.' },
          ],
          multiSelect: false,
        },
        { question: 'Do links open in the browser they were asked for in, or in any?', header: 'Which browser', options: [{ label: 'Any browser' }, { label: 'Only the same one' }], multiSelect: false },
      ];
      bot.asks.push({ id: 'ask-banner', at: Date.now() - 60e3, title: 'Does the cookie banner go on the help pages too?', questions: [{ question: 'Does it?', header: 'Banner', options: [{ label: 'Yes' }, { label: 'No' }], multiSelect: false }] });
      return board;
    });
  };
  var tick = setInterval(function () {
    var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
    if (!row) return;
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    clearInterval(tick);
  }, 120);
})();
