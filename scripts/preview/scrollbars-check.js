// Checks scrollbar rules across platforms (Sidebar.css, StatusBar.css, base.css): the collapsed
// rail and the horizontal usage strip hide their scrollbars on every OS; macOS leaves main panes
// on native overlay scrollbars (`auto`); Linux and Windows give main panes thin theme-colored
// scrollbars without overriding the hidden strips.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/scrollbars-check.js
// @fixture-run: PREVIEW_PLATFORM=linux scripts/preview.sh sessions '' scripts/preview/scrollbars-check.js
// @fixture-run: PREVIEW_PLATFORM=windows scripts/preview.sh sessions '' scripts/preview/scrollbars-check.js
(function () {
  var sw = function (el) { return getComputedStyle(el).scrollbarWidth; };
  var sc = function (el) { return getComputedStyle(el).scrollbarColor; };

  say('scrollbars check: waiting for the board and sidebar');
  until(function () { return q('.ca-board-body') && q('.ca-side-scroll') && q('.ca-statusbar-accts') && q('.ca-sidetoggle'); }, 20000)
    .then(function () {
      var nonMac = document.documentElement.classList.contains('is-linux') || document.documentElement.classList.contains('is-windows');
      var wantWidth = nonMac ? 'thin' : 'auto';
      var board = q('.ca-board-body');
      var side = q('.ca-side-scroll');
      var status = q('.ca-statusbar-accts');
      var thread = q('.ca-thread');
      var panes = [board, side].concat(thread ? [thread] : []);

      check(
        nonMac ? 'main panes use thin scrollbars on Windows and Linux' : 'main panes keep native auto scrollbars on macOS',
        panes.every(function (el) { return sw(el) === wantWidth; }),
        panes.map(function (el) { return el.className + ':' + sw(el); }).join(', '),
      );
      check(
        nonMac ? 'scrollbars on Windows and Linux use the theme color' : 'macOS leaves scrollbar color native',
        nonMac ? sc(board) !== 'auto' && sc(board).indexOf('rgba(0, 0, 0, 0)') >= 0 : sc(board) === 'auto',
        sc(board),
      );
      check('the status bar usage row keeps its scrollbar hidden', sw(status) === 'none', sw(status));

      q('.ca-sidetoggle').click();
      return until(function () { return q('.ca-rail'); }, 3000, 'the folded rail');
    })
    .then(function (rail) {
      check('the folded rail hides its scrollbar on every platform', sw(rail) === 'none', sw(rail));
    })
    .catch(function (e) { check('ran', false, String(e)); })
    .then(done);
})();
