// Checks a limit reset that's about to expire (ui/AccountResets.tsx, expiring.rs): its account's
// card opens by itself over the chip, inside the window, and says when Codealong uses the reset; a
// press elsewhere leaves it up; Let it expire puts it away with a toast whose Undo has Codealong
// use it after all, and the card doesn't open by itself again, but on hover says what you said and
// still offers Use it now, which spends that reset.
// @fixture-run: PREVIEW_USAGE=scripts/preview/resets-expiring-usage-sample.json PREVIEW_RESETS=scripts/preview/resets-expiring-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/resets-expiring-check.js
(function () {
  var chipOf = function (account) {
    return all('.ca-statusbar-accts .ca-uchip').filter(function (c) { return (q('.ca-uchip-name', c) || {}).textContent === account; })[0];
  };
  var card = function () { return q('.ca-usage-popover.has-buttons'); };
  var button = function (text) { return all('.ca-usage-popover button').filter(function (b) { return (b.textContent || b.getAttribute('aria-label')) === text; })[0]; };
  var said = function () { return (q('.ca-resets-text', card()) || {}).textContent || ''; };
  var toast = function () { return q('.ca-toast'); };
  var enter = function (el) { el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body })); };

  until(card, 20000)
    .then(function () {
      check('the card opens by itself, for the account whose reset expires', q('.ca-uchip-name', card()).textContent === 'codex', card().textContent);
      check('it says when the reset expires', /^Limit reset expires in (5h|4h 59m)$/.test(q('.ca-resets-title', card()).textContent), q('.ca-resets-title', card()).textContent);
      check('and when Codealong uses it', /^Codealong uses it in (4h|3h 59m), so it isn’t lost: codex’s limits go back to empty\.$/.test(said()), said());
      check('the chip is marked with a clock though its limits are low', !!q('.ca-uchip-resets', chipOf('codex')));
      var c = card().getBoundingClientRect();
      var at = chipOf('codex').getBoundingClientRect();
      check('it stands over the chip, inside the window', c.bottom <= at.top && c.top >= 0 && c.left >= 0 && c.right <= innerWidth, JSON.stringify({ card: [c.left, c.top, c.right, c.bottom], chip: at.top }));
      document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
      return wait(300);
    })
    .then(function () {
      check('a press elsewhere leaves it up', !!card());
      button('Let it expire').click();
      return until(function () { return !card() && toast(); }, 3000);
    })
    .then(function () {
      check('Let it expire says so, with the way back', /codex’s limit reset will expire unused\./.test(toast().textContent), toast().textContent);
      check('and tells the engine which', JSON.stringify(sent('let_reset_expire')) === JSON.stringify([{ name: 'codex', credit: 'RateLimitResetCredit_a', on: true }]), JSON.stringify(sent('let_reset_expire')));
      all('.ca-toast button').filter(function (b) { return b.textContent === 'Undo'; })[0].click();
      return until(function () { return sent('let_reset_expire').length === 2; }, 3000);
    })
    .then(function () {
      check('Undo has Codealong use it after all', sent('let_reset_expire')[1].on === false, JSON.stringify(sent('let_reset_expire')));
      return wait(500);
    })
    .then(function () {
      check('it doesn’t open by itself again', !card());
      enter(chipOf('codex'));
      return until(card, 3000);
    })
    .then(function () {
      check('on hover it offers it still, with no Close', !!button('Use it now') && !button('Close'));
      return wait(700);
    })
    .then(function () {
      button('Use it now').click();
      return until(function () { return !card() && calls('use_reset').length; }, 3000);
    })
    .then(function () {
      check('Use it now spends that one', JSON.stringify(sent('use_reset')) === JSON.stringify([{ name: 'codex', credit: 'RateLimitResetCredit_a' }]), JSON.stringify(sent('use_reset')));
    })
    .then(done)
    .catch(function (e) { stopped(e.message); });
})();
