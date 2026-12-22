// Two rooms share a message id and the same people. This computer is a
// second computer of Alex's with read-only access to session discussions.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  var now = Date.now();
  function item(id, title, state, assigned, ago) {
    var at = now - ago * 60000;
    return {id: id, title: title, description: '', status: state, assignee: assigned, author: 'a', at: at,
      versions: {}, activity: [{author: 'a', action: 'created this todo', at: at}]};
  }
  function team(room, todos) {
    return {room: room, host: 'b', me: 'desktop', waiting: false, online: true, replicated: true,
      members: [{id:'a', name:'Alex'}, {id:'desktop', name:'Laptop'}, {id:'b', name:'Sam', comment:true}],
      pending: [], identity: {verified:{a:room+'-alex',b:room+'-sam'},owners:{desktop:'a'},requests:[],requesting:null},
      channels:['general'], messages:[], unread:[], active:[], queued:[], localKeys:{}, error:null,
      todoPeople: {a:room+'-alex',b:room+'-sam'}, todos:todos,
      options:{activity:false, titles:false, todos:false, conversations:false}};
  }
  var rooms = window.todoRooms = {
    Northwind: team('north', [
      item('same','Test offline message delivery','inProgress','north-sam',8),
      item('two','Review the invoice layout','inProgress','north-alex',13),
      item('three','Add filters to search','todo',null,25),
      item('four','Check the empty cart on mobile','todo',null,30),
      item('five','Review the checkout flow','done','north-alex',81)
    ]),
    Kestrel: team('bird', [
      item('same','Check the onboarding flow','inProgress','bird-sam',21),
      item('six','Review the home page copy','todo','bird-alex',37),
      item('seven','Test the sign-in screen','todo','old-grant',48)
    ]),
  };
  rooms.Kestrel.active.push({member:'b', presence:{looking:null,typing:false}, feed:{worktrees:[], todos:[{id:'summary',title:'Shared checklist',done:false}]}});
  var first = rooms.Northwind.todos[0];
  first.description = 'Close one laptop, post a message, then reconnect. Check that the other person sees it exactly once.';
  first.activity.unshift({author:'b', action:'started work', at: now - 180000});
  var writes = window.todoWrites = [];
  mockInvoke({
    team_counts: {Northwind:0, Kestrel:0},
    team_view: function (args) {return JSON.parse(JSON.stringify(rooms[args.project] || null));},
    team_change: function (args) {
      var room = rooms[args.project], change = args.change, edit = change.edit;
      if (room.room !== args.room || change.kind !== 'todo') throw Error('Wrong destination');
      writes.push(args);
      if (edit.kind === 'create') {
        var id = 'new-' + writes.length;
        room.todos.push(item(id, edit.title, 'todo', edit.assignee || null, 0));
        return id;
      }
      var task = room.todos.find(function (t) {return t.id === change.id;});
      var key = {rename:'title', describe:'description', assign:'assignee', status:'status'}[edit.kind];
      if ((task.versions[key] || task.id) !== edit.after) return Promise.reject('This field changed.');
      task[key] = edit[key];
      task.versions[key] = 'v' + writes.length;
      return task.id;
    }
  });
  waitFor('[aria-label="Whose todos"] button:last-child').then(function (b) {b.click();});
})();
