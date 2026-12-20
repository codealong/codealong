// Checks the bots' band in Sessions (BotsBand.tsx, bots.ts `botsListedRows`): it leads the list
// with each bot's face in your order and what it stands at; as a window starts, only the active
// bots are listed in rows under it (Security obligations, at work, and not Release captain, who has
// no session); Show 1 idle on its heading lists every bot and Hide idle puts it away again; its
// caret folds the rows away, leaving the faces; a face opens its bot whether its row is listed or
// not, and is ringed while its bot is open; resting on a face shows a card of where it stands and
// its helpers; the + makes a bot, and the View bar has no New bot of its own while there are bots.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-band-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  var faces = function () { return all('.ca-botsband-face'); };
  var rowOf = function (end) { return q('.ca-orchestrators [id$="::' + end + '"]'); };
  var labels = function () { return faces().map(function (f) { return f.getAttribute('aria-label'); }).join(' | '); };
  say('bot band check: waiting for the band');
  until(function () { return faces().length === 2 && rowOf('claude:claude:api-openapi'); }, 20000, 'the band with its two faces and the active bot’s row')
    .then(function () {
      check('the faces go in the bots’ order, each saying where it stands', labels() === 'Release captain, no session | Security obligations, working', labels());
      check('only the active bot is listed in a row', !rowOf('bot:b-rel'));
      var link = q('.ca-botsband-idle');
      check('a link on its heading shows the idle one, as Pinned’s shows its snoozed pins', !!link && link.textContent === 'Show 1 idle' && link.getAttribute('aria-expanded') === 'false', link ? link.textContent : 'no link');
      check('the View bar has no New bot while there are bots', !q('.ca-listbar-newbot'));
      q('.ca-botsband-idle').click();
      return until(function () { return rowOf('bot:b-rel'); }, 3000, 'every bot listed');
    })
    .then(function () {
      check('shown, every bot is listed, and the link hides them again', !!rowOf('claude:claude:api-openapi') && q('.ca-botsband-idle').textContent === 'Hide idle');
      q('.ca-botsband-idle').click();
      return until(function () { return !rowOf('bot:b-rel'); }, 3000, 'only the active bots again');
    })
    .then(function () {
      q('.ca-botsband-fold').click();
      return until(function () { return !rowOf('claude:claude:api-openapi'); }, 3000, 'the rows folded away');
    })
    .then(function () {
      check('folded, the faces stay, on a folded heading', faces().length === 2 && q('.ca-botsband').classList.contains('is-folded'));
      q('.ca-botsband-fold').click();
      return until(function () { return rowOf('claude:claude:api-openapi'); }, 3000, 'the rows back');
    })
    .then(function () {
      faces()[0].click();
      return until(function () { return q('.ca-botinsp'); }, 5000, 'Release captain’s panel, from its face');
    })
    .then(function (panel) {
      check('a face opens its bot when its row isn’t listed', /Release captain/.test((q('.ca-sessinsp-title', panel) || {}).textContent || ''));
      check('and is ringed while it’s open', faces()[0].classList.contains('is-selected') && !faces()[1].classList.contains('is-selected'));
      check('its row stays out of the list', !rowOf('bot:b-rel'));
      faces()[1].dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
      return until(function () { return q('.ca-botcard'); }, 3000, 'a face’s card');
    })
    .then(function (card) {
      check('its card says where it stands and on which session', /Working for/.test(card.textContent) && /session 14/.test(card.textContent), card.textContent);
      check('and names its helpers', /Rotate the staging API keys/.test(card.textContent), card.textContent);
      faces()[1].dispatchEvent(new MouseEvent('mouseout', { bubbles: true, relatedTarget: document.body }));
      q('.ca-botsband-new').click();
      return until(function () { return q('.ca-botdlg'); }, 3000, 'the new bot’s dialog');
    })
    .then(function (dlg) {
      check('the + makes a bot', /New bot/.test(dlg.textContent), dlg.textContent.slice(0, 120));
    })
    .then(done)
    .catch(stopped);
})();
