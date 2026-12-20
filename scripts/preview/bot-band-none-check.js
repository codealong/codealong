// Checks Sessions with no bots (BotsBand.tsx): there's no band, and New bot is in the View bar,
// opening the dialog that makes one, whose lede says a session can make one for you instead.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-band-none-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  say('bot band check: waiting for Sessions');
  until(function () { return q('.ca-listbar-newbot') && q('.ca-sessionlist [id^="row-"]'); }, 20000, 'Sessions with New bot in its bar')
    .then(function (row) {
      check('with no bots there’s no band', !q('.ca-botsband'));
      q('.ca-listbar-newbot').click();
      return until(function () { return q('.ca-botdlg'); }, 3000, 'the new bot’s dialog');
    })
    .then(function (dlg) {
      check('New bot makes one', /New bot/.test(dlg.textContent), dlg.textContent.slice(0, 120));
      // Its lede stays short, and says a session can make one for you instead.
      var lede = dlg.querySelector('.ca-dialog-lede');
      check('its lede says a session can make one', lede && /start a session and ask it to make/.test(lede.textContent), lede && lede.textContent);
      check('its lede is short', lede && lede.textContent.length < 200, lede && lede.textContent.length);
    })
    .then(done)
    .catch(stopped);
})();
