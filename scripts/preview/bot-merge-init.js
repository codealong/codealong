// Shows Security obligations asking whether to merge northwind/api#61, its first choice carrying the
// merge (BotMergeChoice.tsx): in the main window, its session's panel with the ask's tray over the
// box; in the waiting window (`waiting` view), its card. `window.__MERGE_STATE__`, set by a line
// before this file, picks what the card shows: `open` (as asked, the default), `working` (clicked,
// GitHub not done yet), `merged` (clicked and merged), `refused` (clicked and refused, with why),
// `stale` (the PR moved on since it asked), `queue` (its base merges through a queue), or
// `answered` (merged from the ask already, as its conversation keeps it).
//   printf "window.__MERGE_STATE__='refused';\n" | cat - scripts/preview/bot-merge-init.js > /tmp/init.js
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=/tmp/init.js PREVIEW_NAME=bot-merge-refused scripts/preview.sh sessions
//   PREVIEW_FIXTURE=1 PREVIEW_INIT=/tmp/init.js PREVIEW_NAME=bot-merge-refused-card scripts/preview.sh waiting
(function () {
  var state = window.__MERGE_STATE__ || 'open';
  var HEAD = '4c1d9e2a7b3f5c8d0e1f2a3b4c5d6e7f8091a2b3';
  window.__BOTS__ = { started: true, merging: state === 'queue' ? 'queue' : state === 'answered' ? 'answered' : true };
  localStorage.setItem('codealong.project', 'All projects');
  mockInvoke({
    // The PR as GitHub has it as the card shows: as asked, or moved on since.
    merge_box: function (args) {
      return {
        id: 'PR_61', title: 'Rotate the staging API keys', head: state === 'stale' ? '9e0c3b1f7a2d4e6c8b0a1f3e5d7c9b2a4f6e8d01' : HEAD, branch: 'rotate-staging-keys', state: 'OPEN', draft: false,
        mergeable: 'MERGEABLE', mergeState: 'CLEAN', reviewDecision: 'APPROVED', canMerge: true, methods: ['squash'], defaultMethod: 'squash',
        mergeText: { title: '', body: '' }, squashText: { title: '', body: '' }, emails: [], defaultEmail: null, canReady: false, canBypass: false, canAuto: false, canStopAuto: false,
        auto: null, canUpdateBranch: false, queue: state === 'queue', queued: null, deletesBranch: true, branchRef: null, mergedBy: null, number: args.number,
      };
    },
    // Your click, as calls.rs `bot_merge` answers it.
    bot_merge: function () {
      if (state === 'working') return new Promise(function () {});
      if (state === 'refused') return Promise.reject(new Error('#61 still needs an approving review: the push after Lee’s approval dismissed it. Nothing was merged.'));
      return { message: 'Merged #61 as 9f8e7d6.', repo: 'northwind/api', number: 61, merged: true, queued: false, commit: '9f8e7d6c5b4a3f2e1d0c9b8a7f6e5d4c3b2a1f0e' };
    },
  });
  var clicks = state === 'working' || state === 'merged' || state === 'refused';
  var steps = 0;
  var tick = setInterval(function () {
    if (steps++ > 80) return clearInterval(tick);
    // The waiting window goes on to the next of what waits on you (⌘]) until it shows the bot's.
    if (document.documentElement.classList.contains('is-waiting')) {
      var title = (document.querySelector('.ca-sessinsp-title') || {}).textContent || '';
      if (!/Security obligations/.test(title)) {
        var mac = !window.__CODEALONG_PLATFORM__ || window.__CODEALONG_PLATFORM__ === 'mac';
        window.dispatchEvent(new KeyboardEvent('keydown', { key: ']', code: 'BracketRight', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true }));
        return;
      }
    } else if (!document.querySelector('.ca-botconv')) {
      var row = document.querySelector('.ca-orchestrators [id$="::claude:claude:api-openapi"]');
      if (row) row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
      return;
    }
    if (!clicks) return clearInterval(tick);
    var go = document.querySelector('.ca-botmerge-go');
    if (!go) return;
    go.click();
    clearInterval(tick);
  }, 120);
})();
