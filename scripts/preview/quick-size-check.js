// Checks that the quick panel is as tall as what's in it (useQuickSize.ts): short for a prompt, as
// tall as its list with nothing typed, up to a height past which the list scrolls; that while you
// type it only grows, taking the height of what it shows once you pause; that every height it takes
// is said to the window; that a menu of the box's and Start's have the panel make room for them, and
// give it back; that the input grows to its tallest, taking its room from the list, and goes back to
// one line when emptied and on the next open; that opening again says the height it opens at; and
// that set to listen it stays one height, a menu fitting in what the box leaves of it.
//
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-size-check.js
// The board needs enough waiting on you, or started today, to fill the panel.
(function () {
  localStorage.setItem('codealong.quick.project', 'All projects');
  var card = function () { return q('.ca-quick'); };
  var input = function () { return q('.ca-quick-input textarea'); };
  var height = function (el) { return el.getBoundingClientRect().height; };
  var tall = function () { return Math.round(height(card())); };
  var said = function () { return calls('quick_ready').pop()[1].height; };
  // What the card has under its last row: nothing's cut, and it's no taller than that.
  var spare = function () { return Math.round(card().getBoundingClientRect().bottom - q('.ca-quick-content').getBoundingClientRect().bottom); };
  var MOST = 640;
  var PROMPT = 'Tidy the zebrafinch release notes before Friday';
  var LONG = new Array(60).join('A long prompt, pasted with the steps that show the bug and what should happen instead.\n');
  var opened, prompted, oneLine;
  var menu = function (letter) {
    key(window, { key: letter, code: 'Key' + letter.toUpperCase(), metaKey: true });
    return until(function () { return !!q('.ca-quick-box .ca-picker'); }, 3000, '⌘' + letter.toUpperCase() + '’s menu').then(function () {
      return until(function () { return q('.ca-quick-box .ca-picker').getBoundingClientRect().bottom <= card().getBoundingClientRect().bottom; }, 3000, 'the panel making room for ⌘' + letter.toUpperCase() + '’s menu');
    });
  };

  say('quick size check: waiting for the panel');
  until(function () { return calls('quick_ready').length > 0 && !!input() && all('.ca-quick-row').length > 8; }, 30000, 'the quick panel’s list')
    .then(function () { return wait(500); })
    .then(function () {
      opened = tall();
      oneLine = height(input());
      check('with a long list it’s at its tallest, and the list scrolls', opened === MOST && q('.ca-quick-scroll').scrollHeight > q('.ca-quick-scroll').clientHeight, opened + 'px');
      check('and the window has the card and its margins', said() === opened + 40, said() + ' vs ' + opened);
      var before = calls('quick_ready').length;
      // Typed a few letters at a time, as fast as they come.
      var at = [];
      var type1 = function (n) {
        if (n > PROMPT.length) return Promise.resolve();
        type(input(), PROMPT.slice(0, n));
        return wait(60).then(function () { at.push(tall()); return type1(n + 6); });
      };
      return type1(6).then(function () {
        type(input(), PROMPT);
        check('while you type it doesn’t shrink with every key', at.every(function (h) { return h === opened; }), at.join(' '));
        check('nor ask the window for anything', calls('quick_ready').length === before, String(calls('quick_ready').length - before));
        return until(function () { return tall() < opened; }, 5000, 'the panel fitting the prompt').then(function () { return wait(500); });
      });
    })
    .then(function () {
      prompted = tall();
      check('once you pause it fits what it shows', prompted < 400 && spare() === 0, prompted + 'px, ' + spare() + ' to spare');
      check('and so does the window', said() === prompted + 40, said() + ' vs ' + prompted);
      return menu('l');
    })
    .then(function () {
      var m = q('.ca-quick-box .ca-picker').getBoundingClientRect();
      var c = card().getBoundingClientRect();
      var foot = q('.ca-quick-bar').getBoundingClientRect().bottom;
      check('a menu opens over the list, the card growing to hold it', tall() > prompted && tall() <= MOST && m.top >= foot && m.bottom < c.bottom && m.left >= c.left && m.right <= c.right && m.height > 200, JSON.stringify({ card: tall(), menu: m, foot: foot }));
      check('with the window', said() === tall() + 40, said() + ' vs ' + tall());
      key(window, { key: 'Escape' });
      return until(function () { return tall() === prompted; }, 3000, 'the panel going back as the menu closes');
    })
    .then(function () {
      check('and it goes back as the menu closes', said() === prompted + 40, said() + ' vs ' + prompted);
      return menu('b');
    })
    .then(function () {
      // The worktrees under way are folded to a line: unfolding them draws the menu alone again.
      var folded = tall();
      var rows = all('.ca-picker [role="option"]').length;
      q('.ca-picker-more').closest('[role="option"]').click();
      return until(function () { return all('.ca-picker [role="option"]').length > rows && tall() > folded; }, 3000, 'the panel growing with the menu').then(function () {
        var m = q('.ca-quick-box .ca-picker').getBoundingClientRect();
        check('a menu unfolded in place has room made for it too', m.bottom < card().getBoundingClientRect().bottom && said() === tall() + 40, JSON.stringify({ folded: folded, card: tall(), said: said(), menu: Math.round(m.bottom) }));
        key(window, { key: 'Escape' });
        return until(function () { return tall() === prompted; }, 3000, 'the panel going back again');
      });
    })
    .then(function () {
      type(input(), LONG);
      return until(function () { return height(input()) > oneLine * 4 && spare() === 0 && said() === tall() + 40; }, 5000, 'the panel fitting the long prompt');
    })
    .then(function () {
      var grown = height(input());
      // Eight lines and its padding, against one line and its padding.
      check('a long prompt grows the input to its tallest', grown > oneLine * 4, JSON.stringify({ oneLine: oneLine, grown: grown }));
      check('and the card with it, no taller than what it shows', tall() > prompted && tall() < MOST && spare() === 0, tall() + 'px, ' + spare() + ' to spare');
      type(input(), LONG + 'one more');
      return wait(100).then(function () {
        check('a key at its tallest leaves it there', height(input()) === grown, JSON.stringify({ grown: grown, now: height(input()) }));
        // At the input's tallest too, each menu has room in the card.
        return menu('l');
      });
    })
    .then(function () {
      var m = q('.ca-quick-box .ca-picker').getBoundingClientRect();
      check('a menu under it is within the card, at its tallest', tall() <= MOST && m.bottom < card().getBoundingClientRect().bottom && m.height > 200, tall() + 'px, menu ' + Math.round(m.height));
      key(window, { key: 'Escape' });
      type(input(), '');
      return wait(150);
    })
    .then(function () {
      check('emptied, the input goes back to one line and the panel to its list, at once', height(input()) === oneLine && tall() === opened, JSON.stringify({ oneLine: oneLine, now: height(input()), card: tall() }));
      type(input(), PROMPT);
      return wait(100);
    })
    .then(function () {
      window.__quickOpen({}, null);
      return wait(200);
    })
    .then(function () {
      check('the next open starts at one line, at its list’s height', height(input()) === oneLine && tall() === opened, JSON.stringify({ now: height(input()), card: tall() }));
      var h = window.__quickOpen({ prompt: PROMPT }, null);
      check('and one that brings a prompt opens at the prompt’s, which it says as it opens', h === tall() + 40 && tall() < 400, h + ' vs ' + tall());
      h = window.__quickOpen({ room: 400 }, null);
      check('on a screen with less room it keeps to it', h === 400 && tall() === 360, h + ' and ' + tall());
      window.__quickOpen({ listen: true }, null);
      type(input(), LONG);
      return until(function () { return height(input()) > oneLine * 4; }, 3000, 'the input at its tallest, listening');
    })
    .then(function () {
      return menu('t');
    })
    .then(function () {
      var m = q('.ca-quick-box .ca-picker').getBoundingClientRect();
      check('set to listen, a menu keeps within the card too, which stays its height', tall() === 500 && m.bottom <= card().getBoundingClientRect().bottom, JSON.stringify({ card: tall(), below: Math.round(m.bottom - card().getBoundingClientRect().bottom) }));
    })
    .then(done, stopped);
})();
