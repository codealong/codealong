// Choosing a new home checks the remote checkout before a separate, explicit move.
// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/bot-home-check.js
(async function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.botsShown', 'all');
  const path = '/Users/me/projects/northwind';
  mockInvoke({ bot_home: ({ choice }) => ({
    name: 'Security obligations', count: 2, current: 'claude', picked: 'codex',
    accounts: ['auto', 'codex'], account: choice.account || 'auto',
    folders: [[path, 'main']], folder: choice.folder || '',
    warnings: ['The current session’s account (claude) isn’t available here.', ...(choice.folder ? ['Switching from release to main.'] : [])],
    problem: choice.folder ? null : 'Choose a checkout on the destination. No matching branch was found.',
    pending: choice.commit, review: 'latest', files: 14, bytes: 3565158, carried: '14 files, 3.4 MB',
  }) });
  const pick = (label, value) => {
    const select = q('select[aria-label="' + label + '"]');
    select.value = value;
    select.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const row = await until(() => q('.ca-orchestrators [id$="::claude:claude:api-openapi"]'), 20000, 'bot session');
  row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  (await until(() => all('.ca-sessinsp-head .ca-botchip').find((e) => /bot:security/.test(e.textContent) && /Session/.test(e.title)), 5000, 'bot chip')).click();
  await until(() => q('select[aria-label="Home machine"]'), 5000, 'home machine');
  pick('Home machine', '9f8e7d6c5b');
  const move = () => q('.ca-botmove button[type="submit"]');
  await until(() => q('.ca-botmove [role="alert"]'), 5000, 'checkout warning');
  check('no matching checkout prevents the move', move().disabled);
  pick('Destination account', 'codex');
  pick('Destination checkout', path);
  await until(() => move() && !move().disabled, 5000, 'move confirmation');
  check('preview shows the schedules and branch switch', /2 schedules/.test(q('.ca-botmove').textContent) && /release to main/.test(q('.ca-botmove').textContent));
  check('preview says what of its folders moves', /everything in its folder and theirs \(14 files, 3\.4 MB\)/.test(q('.ca-botmove').textContent));
  check('nothing moved by picking a machine', sent('bot_home').every((a) => !a.choice.commit));
  move().click();
  await until(() => !q('.ca-botmove'), 5000, 'move requested');
  const commits = sent('bot_home').map((a) => a.choice).filter((c) => c.commit);
  check('one move, with the confirmed destination', commits.length === 1 && commits[0].reviewed === 'latest' && commits[0].device === '9f8e7d6c5b' && commits[0].account === 'codex' && commits[0].folder === path);
  mockInvoke({ bot_move_status: () => ({ device: 'Mac mini', ticket: 'transfer-1', cancelling: false }), cancel_bot_move: () => 'Move cancelled.' });
  (await until(() => all('.ca-sessinsp-head .ca-botchip').find((e) => /bot:security/.test(e.textContent) && /Session/.test(e.title)), 5000, 'bot chip again')).click();
  const cancel = await until(() => all('.ca-botmove button').find((b) => b.textContent === 'Cancel move'), 5000, 'pending move');
  check('names the destination', q('.ca-botmove').textContent.includes('Mac mini'));
  cancel.click();
  await until(() => !q('.ca-botmove'), 5000, 'cancelled');
  const requests = sent('cancel_bot_move');
  check('only cancels the displayed move', requests.length === 1 && requests[0].ticket === 'transfer-1' && requests[0].bot === commits[0].bot);
  done();
})().catch(stopped);
