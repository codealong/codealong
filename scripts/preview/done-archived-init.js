// Opens Done & Archived at the end of Sessions (SessionsView.tsx `ArchivedSection`) on the made-up
// Mac's Northwind, where two sessions are Done (one marked done an hour ago, its worktree kept
// three days; one past its days, kept while its pull request is open) above one that's Archived:
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/done-archived-init.js PREVIEW_NAME=done-archived scripts/preview.sh
(function () {
  localStorage.setItem('codealong.project', 'Northwind');
  var open = function () {
    var toggle = document.querySelector('.ca-archived .ca-bay button');
    if (!toggle) return void setTimeout(open, 50);
    toggle.click();
    // Then down to it, once its rows have loaded.
    var shown = function () {
      var rows = document.querySelectorAll('.ca-archived .ca-lane');
      if (rows.length === 0) return void setTimeout(shown, 50);
      document.querySelector('.ca-archived').scrollIntoView({ block: 'end' });
    };
    shown();
  };
  open();
})();
