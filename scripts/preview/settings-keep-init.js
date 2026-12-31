// Opens Settings › Automation at Delete old conversations, for a screenshot: with its accounts
// shown, or, with `window.__KEEP_DIALOG__` set by a script before this one,
// with the dialog that says what goes.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/settings-keep-init.js PREVIEW_NAME=settings-keep scripts/preview.sh sessions
(function () {
  var tries = 0;
  var by = function (list, text) { return Array.prototype.filter.call(list, function (b) { return b.textContent.trim().indexOf(text) === 0; })[0]; };
  var open = setInterval(function () {
    tries += 1;
    var nav = by(document.querySelectorAll('.ca-settings-nav button'), 'Automation');
    var field = Array.prototype.filter.call(document.querySelectorAll('.ca-settings-pane .ca-field'), function (f) { return f.firstElementChild && f.firstElementChild.textContent === 'Delete old conversations'; })[0];
    if (field) {
      clearInterval(open);
      if (window.__KEEP_DIALOG__) by(field.querySelectorAll('[role="radio"]'), 'After 30 days').click();
      else by(field.querySelectorAll('button'), 'Set by account').click();
      setTimeout(function () { field.scrollIntoView({ block: 'center' }); }, 50);
    } else if (nav) nav.click();
    else if (document.querySelector('.ca-side-config')) document.querySelector('.ca-side-config').click();
    if (tries > 200) clearInterval(open);
  }, 50);
})();
