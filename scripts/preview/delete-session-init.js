// Opens Delete… (ui/DeleteSessionDialog.tsx) on the first session of the made-up Mac's Northwind,
// as the last item of its right-click menu does:
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/delete-session-init.js PREVIEW_NAME=delete-session scripts/preview.sh
(function () {
  localStorage.setItem('codealong.project', 'Northwind');
  var row = function () { return document.querySelector('.ca-lane.is-agent'); };
  window
    .until(row, 20000, 'a session row')
    .then(function () { return window.menuOf(row()); })
    .then(function () {
      var choose = window.menuItem('Delete…');
      if (choose) choose();
    });
})();
