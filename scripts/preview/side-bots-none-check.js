// Checks the window with no bots (SideBots.tsx): Sessions has no Bots, and the sidebar has New bot,
// whose page (BotDialog.tsx) makes one, saying a session can make one for you instead; its way back
// goes to what was there.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/side-bots-none-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  say('side bots check: waiting for Sessions');
  until(function () { return q('.ca-side-newbot') && q('.ca-sessionlist [id^="row-"]'); }, 20000, 'Sessions, and New bot in the sidebar')
    .then(function () {
      check('with no bots Sessions has no Bots', !q('.ca-orchestrators') && !q('.ca-sidebot'));
      q('.ca-side-newbot').click();
      return until(function () { return q('.ca-botdlg'); }, 3000, 'the new bot’s page');
    })
    .then(function (page) {
      check('New bot makes one', /New bot/.test(page.textContent), page.textContent.slice(0, 120));
      check('what it should do has the keyboard', document.activeElement === q('textarea[aria-label="What it should take care of"]', page));
      // Its lede stays short, and says a session can make one for you instead.
      var lede = page.querySelector('.ca-dialog-lede');
      check('its lede says a session can make one', lede && /start a session and ask it to make/.test(lede.textContent), lede && lede.textContent);
      check('its lede is short', lede && lede.textContent.length < 200, lede && lede.textContent.length);
      q('.ca-panelback', page).click();
      return until(function () { return !q('.ca-botdlg'); }, 3000, 'the page gone');
    })
    .then(function () { check('and the list is back', getComputedStyle(q('.ca-board')).visibility === 'visible'); })
    .then(done)
    .catch(stopped);
})();
