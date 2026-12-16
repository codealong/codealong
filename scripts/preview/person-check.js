// @fixture-run: PREVIEW_INIT=scripts/preview/person-init.js PREVIEW_WAIT=30000 scripts/preview.sh sessions '' scripts/preview/person-check.js
(async function () {
  function press(label) {
    return waitFor(function () {
      return all('.ca-person button:enabled').find(function (b) {return b.textContent.trim() === label;});
    }).then(function(b) {b.click();});
  }
  await waitFor('.ca-person input');
  check('routine status contains no secret', window.personCalls.join() === 'view' && !q('.ca-person textarea'));
  await press('Recovery code');
  await press('Reveal recovery code');
  await waitFor('.ca-person textarea');
  check('only shown on request', q('.ca-person textarea').value === 'SAMPLE-ONLY');
  await press('Back to identity');
  await press('Rotate key');
  check('hides the secret', !q('.ca-person textarea'));
  await press('Rotate signing key');
  await waitFor(function () {return q('.ca-person').textContent.includes('Signing key 2');});
  await press('Use another computer');
  await press('Create request');
  await waitFor('.ca-person textarea');
  var input = q('.ca-person input:not([readonly])');
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'approval');
  input.dispatchEvent(new Event('input', {bubbles:true}));
  await press('Use this identity');
  await waitFor(function () {return q('.ca-person input').value === 'restored';});
  check('new identity shown after transfer', window.personCalls.join() === 'view,reveal,rotate,request,accept');
  check('no implicit vault access', !window.vaultCalls.length);
  await press('1Password backup');
  await press('Connect to 1Password');
  var account = await waitFor('.ca-person select');
  function pick(element, value) {
    element.value = value;
    element.dispatchEvent(new Event('change', {bubbles:true}));
  }
  function status(text) {
    return waitFor(function () {return q('.ca-person').textContent.includes(text);});
  }
  function enabled(label) {
    return all('.ca-person button:enabled').some(function (b) {return b.textContent.trim() === label;});
  }
  check('multiple accounts need a choice', !account.value && !enabled('Back up to 1Password'));
  pick(account, 'personal');
  await press('Back up to 1Password');
  await status('backed up and verified');
  check('backup pins person and account', window.vaultCalls[1].account === 'personal' && window.vaultCalls[1].uuid === 'restored');
  await press('Verify backup');
  await status('matches your identity');
  pick(account, 'work');
  await press('Verify backup');
  await status('No backup for this person');
  check('another account clears previous success', !q('.ca-person [role=status]'));
  pick(account, 'personal');
  await press('Restore from 1Password');
  var choice = await waitFor(function () {return all('.ca-person select')[1];});
  check('finding backups cannot restore', !enabled('Restore identity') && window.vaultCalls.at(-1).kind === 'find');
  var saved = choice.options[1].value;
  pick(choice, saved);
  await press('Cancel');
  await press('Restore from 1Password');
  choice = await waitFor(function () {return all('.ca-person select')[1];});
  check('cancel forgets the selection', !choice.value && !enabled('Restore identity'));
  pick(choice, saved);
  await press('Restore identity');
  await waitFor(function () {return q('.ca-person input').value === saved;});
  var last = window.vaultCalls.at(-1);
  check('restore confirms both identities', last.uuid === saved && last.current === 'restored' && last.account === 'personal');
  check('never revealed the vault secret', !q('.ca-person textarea') && window.personCalls.join() === 'view,reveal,rotate,request,accept');
  await press('Close');
  await waitFor(function () {return !q('.ca-person input');});
  check('close drops transfer state', !q('.ca-person textarea'));
  done();
})().catch(stopped);
