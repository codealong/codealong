// Checks that a PR's page reads as a conversation does (PrInspector.tsx, Markdown.css), in the PRs
// view's panel and on its card in the waiting window (asked 2026-12-24): its description's words,
// headings, lists, quotes, code, links and tables are drawn as an agent's Markdown is; no rule parts
// what scrolls from the box at its foot, under which it fades out; and all of its header scrolls
// away under the title, its tabs too, only the files' filter staying at the top, while a tab shown
// from the box's own line comes back into view with its bar.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh prs '' scripts/preview/pr-page-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_INIT=scripts/preview/waiting-review-init.js scripts/preview.sh waiting '' scripts/preview/pr-page-check.js
(async function () {
  localStorage.setItem('codealong.project', 'All projects');
  var para = '<p>One line of what it does, and <a href="https://example.com/a">where to read on</a>.</p>';
  var html = '<h1>What</h1>' + para + '<h2>Why</h2><p>It took <code>8.4s</code>.</p><ul><li>One<ul><li>Inside it</li></ul></li><li><p>Two</p></li></ul>' +
    '<blockquote><p>Nothing is stored.</p></blockquote><pre><code>npm test\nnpm run lint</code></pre><table><tbody><tr><th>Session</th></tr><tr><td>Short</td></tr></tbody></table><hr>' + Array(30).join(para);
  // The same as Markdown.tsx writes it, with its classes.
  var ours = '<h4 class="ca-md-h ca-md-h1">What</h4><p>One line of what it does, and <a class="ca-md-a">where to read on</a>.</p><h4 class="ca-md-h">Why</h4><p>It took <code class="ca-ic">8.4s</code>.</p>' +
    '<ul><li>One<ul><li>Inside it</li></ul></li></ul><blockquote>Nothing is stored.</blockquote><pre>npm test</pre><div class="ca-md-table"><table><tbody><tr><th>Session</th></tr><tr><td>Short</td></tr></tbody></table></div><hr>';
  var files = ['src/one.ts', 'src/two.ts'].concat(Array.apply(null, Array(24)).map(function (_, i) { return 'src/more/part' + i + '.ts'; }));
  mockInvoke({
    pr_detail: function () {
      return { bodyHtml: html, mergeable: null, commits: 2, reviews: [], requested: [], comments: [], moreFiles: false, files: files.map(function (p) { return { path: p, previous: null, status: 'modified', additions: 1, deletions: 1, patch: '@@ -1 +1 @@\n-a\n+b', commentable: true }; }) };
    },
  });
  try {
    await until(function () { return q('.ca-prbody') || q('.ca-prrow'); }, 20000, 'a PR');
    if (!q('.ca-prbody')) q('.ca-prrow').dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
    var body = await until(function () { return q('.ca-prbody > table') && q('.ca-prbody'); }, 5000, 'the description');

    var probe = document.createElement('div');
    probe.className = 'ca-md';
    probe.style.cssText = 'font: var(--type-reading); color: var(--ink)';
    probe.innerHTML = ours;
    body.after(probe);
    var LOOKS = ['fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'color', 'backgroundColor', 'paddingLeft', 'paddingTop', 'borderLeftWidth', 'borderLeftColor', 'borderRadius', 'textDecorationLine', 'textDecorationColor', 'whiteSpaceCollapse'];
    var ROOM = ['marginTop', 'marginBottom'];
    var differs = function (theirs, mine, room) {
      var a = getComputedStyle(q(theirs, body)), b = getComputedStyle(q(mine, probe));
      return LOOKS.concat(room ? ROOM : []).filter(function (k) { return a[k] !== b[k]; }).map(function (k) { return theirs + ' ' + k + ' ' + a[k] + ', ' + b[k] + ' in a conversation'; });
    };
    var apart = [].concat(
      differs('h1', '.ca-md-h1', true), differs('h2', '.ca-md-h:not(.ca-md-h1)', true), differs('p', 'p', true), differs('p > a', '.ca-md-a'), differs('p > code', '.ca-ic'),
      differs('ul', 'ul', true), differs('li > ul', 'li > ul', true), differs('blockquote', 'blockquote', true), differs('pre', 'pre', true), differs('th', 'th'), differs('td', 'td'), differs('hr', 'hr')
    );
    probe.remove();
    check('its description is drawn as an agent’s Markdown is', apart.length === 0, apart.join('; '));
    var item = getComputedStyle(q('li > p', body));
    check('an item written as a paragraph sits as one that isn’t', item.marginTop === '0px' && item.marginBottom === '0px', item.marginTop + ' ' + item.marginBottom);

    var scroller = body.closest('.ca-prinsp'), foot = q('.ca-prreview-box');
    var edges = [getComputedStyle(foot).borderTopWidth, getComputedStyle(scroller).borderBottomWidth, getComputedStyle(q('.ca-prtabs > .ca-tabs')).borderBottomWidth];
    check('no rule is drawn over its box, nor under its tabs', edges.every(function (w) { return w === '0px'; }), edges.join(' '));
    check('what scrolls fades out under the box', /gradient/.test(getComputedStyle(scroller).maskImage), getComputedStyle(scroller).maskImage);

    var above = function (el) { return el.getBoundingClientRect().bottom <= scroller.getBoundingClientRect().top + 1; };
    var title = q('.ca-panelhead-name > h3').getBoundingClientRect().top;
    check('it all fits a page that scrolls', scroller.scrollHeight > scroller.clientHeight + 300, scroller.scrollHeight + ' in ' + scroller.clientHeight);
    scroller.scrollTop = scroller.scrollHeight;
    check('its header scrolls away whole, the tabs too', above(q('.ca-prinsp-head')) && above(q('.ca-prtabs')), JSON.stringify([q('.ca-prtabs').getBoundingClientRect().bottom, scroller.getBoundingClientRect().top]));
    check('and its title stays', q('.ca-panelhead-name > h3').getBoundingClientRect().top === title);

    var tab = function (name) { return all('.ca-prtabs [role="tab"]').filter(function (t) { return t.firstChild.textContent === name; })[0]; };
    scroller.scrollTop = 0;
    q('.ca-prtabs .ca-prinsp-files').click();
    await until(function () { return tab('Changes').getAttribute('aria-selected') === 'true' && q('.ca-prfiles-top'); }, 3000, 'how much it changes goes to its files');
    scroller.scrollTop = scroller.scrollHeight;
    var filter = q('.ca-prfiles-top').getBoundingClientRect();
    check('the files’ filter stays at the top as they scroll', Math.abs(filter.top - scroller.getBoundingClientRect().top) <= 1 && above(q('.ca-prtabs')), filter.top + ' / ' + scroller.getBoundingClientRect().top);
  } catch (e) {
    return stopped(e);
  }
  done();
})();
