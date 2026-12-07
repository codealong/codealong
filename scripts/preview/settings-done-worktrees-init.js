// Opens Settings › Automation scrolled to how long a done session's worktree stays
// (`[sessions] keep_done_worktrees`), for a screenshot of it with Hibernate idle sessions above it
// (preview.sh's sessions view).
//   PREVIEW_INIT=scripts/preview/settings-done-worktrees-init.js PREVIEW_NAME=settings-done-worktrees scripts/preview.sh sessions
//   PREVIEW_SCHEME=dark PREVIEW_NAME=settings-done-worktrees PREVIEW_INIT=scripts/preview/settings-done-worktrees-init.js scripts/preview.sh sessions
(function () {
  var tries = 0;
  var open = setInterval(function () {
    tries += 1;
    var gear = document.querySelector('.ca-side-config');
    var nav = Array.prototype.filter.call(document.querySelectorAll('.ca-settings-nav button'), function (b) { return b.textContent.trim() === 'Automation'; })[0];
    if (nav) {
      nav.click();
      var field = Array.prototype.filter.call(document.querySelectorAll('.ca-settings-pane .ca-field > span'), function (s) { return s.textContent === 'Hibernate idle sessions'; })[0];
      if (field) {
        field.scrollIntoView({ block: 'start' });
        clearInterval(open);
      }
    } else if (gear) {
      gear.click();
    }
    if (tries > 200) clearInterval(open);
  }, 50);
})();
