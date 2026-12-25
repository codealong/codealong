// The usage bar with accounts whose command lines have a newer version out, and Codex's card up,
// for a screenshot of the chips' marks and the card.
//   PREVIEW_USAGE=scripts/preview/usage-sample.json PREVIEW_CLI_VERSIONS=scripts/preview/cli-versions-sample.json PREVIEW_INIT=scripts/preview/cli-versions-init.js PREVIEW_NAME=cli-versions scripts/preview.sh sessions
(function () {
  var tries = 0;
  var hover = function () {
    var chip = Array.prototype.filter.call(document.querySelectorAll('.ca-statusbar-accts .ca-uchip'), function (c) {
      return c.querySelector('.ca-uchip-update');
    })[0];
    if (!chip) {
      if (tries++ < 80) setTimeout(hover, 100);
      return;
    }
    chip.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
  };
  setTimeout(hover, 300);
})();
