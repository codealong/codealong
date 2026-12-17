// Two teammates in Sessions. The first publishes from a linked computer.
// Only opening a shared row can ask for transcript text.
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  var now = Date.now();
  var views = {};
  var feeds = [];
  function add(project, owner, person, name, repo, branch, title, state, minutes) {
    var session = {id: 's', title: title, status: state, at: now - minutes * 60000, conversation: true};
    var worktrees = [{id:'w', repo:repo, branch:branch, pr:null, sessions:[session]}];
    feeds.push({project:project, room:project, owner:owner, person:person, name:name, offline:false, worktrees:worktrees});
    var owners = {};
    if (person !== owner) owners[owner] = person;
    views[project] = {
      me:'me', host:'me', room:project, waiting:false, online:true, channels:['general'], pending:[],
      members:[{id:'me',name:'Alex',comment:true},{id:person,name:name,comment:true}],
      identity:{owners:owners,requests:[],requesting:null},
      messages:[], queued:[], unread:[], localKeys:{}, error:null, options:{activity:true,titles:true,conversations:true,todos:false},
      active:[{member:owner,presence:{looking:null,typing:false},feed:{worktrees:worktrees,todos:[]}}]
    };
    if (person !== owner) views[project].members.push({id:owner, name:'Laptop', comment:true});
  }
  add('Kestrel','laptop','sam','Sam','kestrel/mobile','onboarding','Review account setup','working',1);
  add('Northwind','maya','maya','Maya','northwind/shop','billing','Verify invoice totals','idle',9);
  feeds[0].worktrees[0].sessions.push({id:'helper', parent:'s', title:'Check sign-in on mobile', status:'working', at:now, conversation:true});
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var value = real(cmd, args, options);
    if (cmd !== 'get_board') return value;
    return value.then(function (board) {
      board.lanes.forEach(function (lane) {
        var v = views[lane.project];
        if (!window.mineTarget && lane.project === 'Northwind' && lane.sessions.length) {
          window.mineTarget = {kind:'session', laneId:lane.id, key:lane.sessions[0].key};
        }
        if (v) lane.sessions.forEach(function (s) {v.localKeys['local-' + s.key] = s.key;});
      });
      return board;
    });
  };
  window.teamReads = [];
  window.teamPosts = [];
  mockInvoke({
    team_counts: {Kestrel:0,Northwind:0},
    team_sessions: function (args) {return feeds.filter(function (f) {return !args.project || args.project === f.project;});},
    team_view: function (args) {return views[args.project] || null;},
    team_page: function (args) {window.teamReads.push(args); return {before:null, turns:[]};},
    team_change: function (args) {window.teamPosts.push(args); return null;}
  });
})();
