// @fixture-run: PREVIEW_DEVICES=scripts/preview/devices-sample.json scripts/preview.sh sessions '' scripts/preview/personal-todos-check.js
(async function () {
  window.__keepConfig = true;
  (await waitFor('.ca-side-config')).click();
  (await waitFor(function () { return all('.ca-settings-nav button').find(function (b) {return b.textContent.trim() === 'Devices';}); })).click();
  var label = await waitFor(function () { return all('.ca-settings label').find(function (l) {return l.textContent.includes('Sync personal todos');}); });
  var prior = (await window.__TAURI_INTERNALS__.invoke('get_config')).config.devices;
  check('private sync starts off', !label.querySelector('input').checked);
  label.querySelector('input').click();
  await waitFor(function () {return window.__keptConfig?.devices.sync_todos;});
  var next = window.__keptConfig.devices;
  check('private sync is independent of control and dashboard sharing',
    next.remote_control === prior.remote_control && !!next.sync_dashboards === !!prior.sync_dashboards);
  check('sync describes what stays here', label.textContent.includes('files stay here') && label.textContent.includes('deletions made while off'));
  done();
})().catch(stopped);
