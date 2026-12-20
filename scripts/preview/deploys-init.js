// Merged PRs in each of the ways a deploy can stand (deploys.rs, prStatus.ts `mergedPill`), in PRs
// with Merged & closed shown, for a screenshot of their pills: the made-up Mac's merged PR made
// four, one not deployed yet, one deploying, one whose deploy failed and one deployed.
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=scripts/preview/deploys-init.js PREVIEW_NAME=deploys scripts/preview.sh prs
//   PREVIEW_FIXTURE=1 PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/deploys-init.js PREVIEW_NAME=deploys scripts/preview.sh prs
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'prs');
  var hour = 60 * 60e3;
  var ways = [
    { number: 421, title: 'Add a dark theme to the dashboard', ago: 0.5, deploy: { state: 'waiting', environment: 'production' } },
    { number: 419, title: 'Cache the product list', ago: 2, deploy: { state: 'deploying', environment: 'production', says: 'Deploying: Migrations', url: 'https://github.com/northwind/northwind-app/actions/runs/7' } },
    { number: 414, title: 'Send receipts by email', ago: 26, deploy: { state: 'failed', environment: 'production', says: 'Deploy failed: Server', url: 'https://github.com/northwind/northwind-app/actions/runs/6' } },
    { number: 0, ago: 0, deploy: { state: 'deployed', environment: 'production', at: Date.now() - 20 * hour, url: 'https://github.com/northwind/northwind-app/actions/runs/5' } },
  ];
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      var merged = board.prs.find(function (pr) { return pr.state === 'merged'; });
      if (!merged || board.prs.some(function (pr) { return pr.deploy; })) return board;
      ways.forEach(function (w) {
        if (!w.number) {
          merged.deploy = w.deploy;
          return;
        }
        var slug = merged.repoSlug;
        var at = Date.now() - w.ago * hour;
        board.prs.push(Object.assign({}, merged, {
          key: slug + '#' + w.number,
          number: w.number,
          title: w.title,
          url: 'https://github.com/' + slug + '/pull/' + w.number,
          head: 'deploy-' + w.number,
          lanes: [],
          sessions: [],
          mergedAt: at,
          closedAt: at,
          updatedAt: at,
          deploy: w.deploy,
        }));
      });
      return board;
    });
  };
  // Merged & closed is folded until shown.
  var tries = 0;
  var show = setInterval(function () {
    var button = Array.prototype.find.call(document.querySelectorAll('button.ca-bay-toggle[aria-expanded="false"]'), function (b) { return /^Merged & closed/.test(b.textContent); });
    if (button) button.click();
    if (button || ++tries > 100) clearInterval(show);
  }, 50);
})();
