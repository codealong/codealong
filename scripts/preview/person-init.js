// Fixture only. No keychain, real credentials or project connection.
(async function () {
  var person = {uuid:'7c42d790-feaa-49d0-a053-1c0235d7e918',generation:1,used:false,value:null};
  var events = window.personCalls = [];
  mockInvoke({person_identity: function(args) {
    var action = args.action;
    events.push(action.kind);
    var value = null;
    if (action.kind === 'rotate') person.generation++;
    if (action.kind === 'reveal') value = 'SAMPLE-ONLY';
    if (action.kind === 'request') value = 'new computer request';
    if (action.kind === 'accept') person.uuid = 'restored';
    return Object.assign({},person,{value:value});
  }});
  function button(label, within) {
    return all(within + ' button').find(function (b) { return b.textContent.trim() === label; });
  }
  (await waitFor('.ca-side-config')).click();
  (await waitFor(function () {return button('Devices','.ca-settings-nav');})).click();
  (await waitFor(function () {return button('Manage identity','.ca-person');})).click();
  await waitFor('.ca-person input');
})().catch(stopped);
