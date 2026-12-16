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
  await press('Close');
  await waitFor(function () {return !q('.ca-person input');});
  check('close drops transfer state', !q('.ca-person textarea'));
  done();
})().catch(stopped);
