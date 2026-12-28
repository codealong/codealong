// Checks the files a bot put in front of you in its conversation (BotConversation.tsx `Files`,
// botConversation.ts `botRows`): the card its session's record has, above the reply that's about it,
// which says when for both; in a turn something else woke it for, out of the line that turn folds
// into, saying when and what woke it itself; no wider than the conversation; and each opening in the
// preview.
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json scripts/preview.sh sessions '' scripts/preview/bot-files-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_WAIT=60000 PREVIEW_FILES=src-tauri/crates/engine/src/fixture/presented.json scripts/preview.sh sessions '' scripts/preview/bot-files-check.js
(async function () {
  window.__BOTS__ = { started: true, atWork: true, files: true };
  localStorage.setItem('codealong.project', 'All projects');
  // Every bot listed in rows, not only the active ones a window starts with (BotRows.tsx).
  localStorage.setItem('codealong.botsShown', 'all');
  const row = await until(() => q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'), 20000, 'the bot’s session’s row');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  const conv = await until(() => q('.ca-sessinsp .ca-botconv'), 10000, 'its conversation');
  await until(() => all('.ca-present', conv).length === 2, 10000, 'the cards').catch(() => {});
  const cards = all('.ca-present', conv);
  const captions = cards.map((c) => q('.ca-present-caption', c).textContent);
  check('what it put in front of you is there, in either turn', captions.join(' | ') === 'This week’s two views of the studio | The lobby’s repairs, before and after', captions.join(' | '));
  if (cards.length !== 2) return done();
  const [views, page] = cards;
  const foot = (card) => q('.ca-botconv-foot', card.closest('.ca-botconv-said'));
  const rows = [...conv.children].map((r) => (r.contains(views) ? 'views' : r.contains(page) ? 'page' : r.textContent));
  const at = rows.indexOf('page');
  check('the page is between what you asked and the reply about it', /show me the page/.test(rows[at - 1] || '') && /^The page is open above/.test(rows[at + 1] || ''), rows.slice(-6).join(' | '));
  check('its reply says when, not the card', !foot(page), foot(page) && foot(page).textContent);
  check('one in a turn that folds says when and what woke it, over the line it folds into', /ago.*Weekly views/.test(foot(views)?.textContent || '') && /^1 quiet turn/.test(rows[rows.indexOf('views') + 1] || ''), `${foot(views)?.textContent} | ${rows[rows.indexOf('views') + 1]}`);
  await until(() => { const p = all('.ca-present-shot img', views); return p.length === 2 && p.every((i) => i.complete && i.naturalWidth > 0); }, 10000, 'its pictures').catch(() => {});
  check('its pictures show in it', all('.ca-present-shot img', views).filter((i) => i.naturalWidth > 0).length === 2);
  check('neither is wider than the conversation', cards.every((c) => c.scrollWidth <= c.clientWidth + 1 && c.getBoundingClientRect().right <= conv.getBoundingClientRect().right));
  const fromEnd = Math.round(conv.scrollHeight - conv.scrollTop - conv.clientHeight);
  check('the conversation is at its end once they’ve come', fromEnd <= 1, `${fromEnd}px from it`);
  q('.ca-fileline', page).click();
  await until(() => q('.ca-fileview'), 10000, 'the preview').catch(() => {});
  check('a click opens the page in the preview', q('.ca-fileview-title')?.textContent === 'tour.html', q('.ca-fileview-title')?.textContent);
  done();
})().catch(stopped);
