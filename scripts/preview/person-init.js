// Fixture only. No keychain, real credentials or project connection.
(async function () {
  var person = {uuid:'7c42d790-feaa-49d0-a053-1c0235d7e918',generation:1,used:false,value:null};
  var events = window.personCalls = [];
  var vault = window.vaultCalls = [];
  var saved = '2626c2dc-df42-4c4f-821d-4eaed1084143';
  mockInvoke({person_vault: function(args) {
    var action = args.action;
    vault.push(action);
    if (action.kind === 'accounts') return {kind:'accounts', accounts:[
      {id:'personal', email:'alex@example.org', url:'my.1password.com'},
      {id:'work', email:'alex@example.org', url:'work.1password.com'}
    ]};
    if (action.kind === 'find') return {kind:'found', identities:[saved,person.uuid]};
    if (action.kind === 'backup') return {kind:'saved'};
    if (action.kind === 'verify') {
      if (action.account === 'work') return Promise.reject('No backup for this person in this account.');
      return {kind:'verified'};
    }
    if (action.kind === 'restore') {
      person.uuid = action.uuid;
      return {kind:'restored',person:Object.assign({},person)};
    }
    throw new Error('Unexpected vault action');
  },person_identity: function(args) {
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
