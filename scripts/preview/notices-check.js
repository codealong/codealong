// Checks the notices in the accounts bar (ui/Notices.tsx): several are one chip that says how
// many, its card, over the chip as the bar is at the window's foot, lists each, a review that didn't start is tried again from its Try again, a
// notice dismissed there leaves the others, config.toml's opens Settings on the file, and the
// chip's own button dismisses what's left. Dismissals are kept.
// @fixture-run: PREVIEW_NOTICES=scripts/preview/notices-sample.json PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/notices-check.js
(function () {
  var label = function () { var c = q('.ca-notice-open'); return c ? c.textContent : null; };
  var kept = function () { return JSON.parse(window.localStorage.getItem('codealong.dismissedNotices') || '[]'); };
  var button = function (text) { return all('.ca-notice-card button').filter(function (b) { return b.textContent === text; })[0]; };
  var openCard = function () {
    q('.ca-notice-open').click();
    return until(function () { return q('.ca-notice-card'); }, 3000);
  };
  mockInvoke({ flush_dns: 'DNS cache flushed.' });
  window.localStorage.removeItem('codealong.dismissedNotices');

  until(function () { return q('.ca-notice-open'); }, 20000)
    .then(function () {
      check('several are one chip', label() === '3 problems', label());
      check('nothing in the sidebar', !q('.ca-side-warnings'));
      return openCard();
    })
    .then(function () {
      var c = q('.ca-notice-card').getBoundingClientRect();
      var at = q('.ca-notice').getBoundingClientRect();
      check('the card opens over its chip, inside the window', c.bottom <= at.top && c.top >= 0, JSON.stringify({ card: [c.top, c.bottom], chip: at.top }));
      var titles = all('.ca-notice-title').map(function (t) { return t.textContent; });
      check('the card lists each', titles.join(' | ') === "GitHub rate limit reached | config.toml has a problem | A pull request wasn't reviewed", titles.join(' | '));
      check('and says until when', /^Until \d+:\d\d [AP]M, in 1[12]m$/.test((q('.ca-notice-until') || {}).textContent || ''), (q('.ca-notice-until') || {}).textContent);
      var again = all('.ca-notice-item').filter(function (s) { return all('button', s).some(function (b) { return b.textContent === 'Try again'; }); });
      check('only the review that did not start offers Try again', again.length === 1 && /wasn't reviewed/.test(again[0].textContent), again.length);
      button('Try again').click();
      return until(function () { return calls('review_pr_again').length > 0; }, 3000);
    })
    .then(function () {
      var asked = sent('review_pr_again')[0];
      check('Try again tries its review again', asked.key === 'acme/web#1238', JSON.stringify(asked));
      check('and closes the card', !q('.ca-notice-card'));
      return until(function () { return /Reviewing #1238 again/.test(document.body.textContent); }, 3000, 'the toast saying what the engine did');
    })
    .then(function () {
      return openCard();
    })
    .then(function () {
      button('Dismiss').click();
      return until(function () { return all('.ca-notice-item').length === 2; }, 3000);
    })
    .then(function () {
      check('one dismissed, the others stay', label() === '2 problems' && !!q('.ca-notice-card'), label());
      check('the dismissal is kept', kept().length === 1 && kept()[0].indexOf('github') === 0, JSON.stringify(kept()));
      button('Open config.toml').click();
      return until(function () { return q('.ca-dialog'); }, 3000);
    })
    .then(function () {
      check('its file opens in Settings', !q('.ca-notice-card') && /config\.toml/.test(q('.ca-dialog').textContent));
      q('.ca-notice-x').click();
      return until(function () { return !q('.ca-notice'); }, 3000);
    })
    .then(function () {
      check('the chip dismisses what is left', kept().length === 3, JSON.stringify(kept()));
      window.__emit('window-notice', { notice: { key: 'dns', title: 'DNS lookups disagree', text: 'A direct DNS lookup worked.' } });
      return until(function () { return label() === 'DNS lookups disagree'; }, 3000);
    })
    .then(openCard)
    .then(function () {
      check('showing the DNS notice never flushes anything', calls('flush_dns').length === 0);
      button('Flush DNS…').click();
      return until(function () { return /DNS cache flushed/.test(document.body.textContent); }, 3000);
    })
    .then(function () {
      check('one click asks the local app once and closes the card', calls('flush_dns').length === 1 && !q('.ca-notice-card'));
    })
    .then(done)
    .catch(function (e) { stopped(e.message + ' at: ' + (label() || 'no chip')); });
})();
