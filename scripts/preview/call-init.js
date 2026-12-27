// Shows the call window (preview.sh's call view) partway through a call, for a screenshot:
// `window.__CALL_SHOWS__` is `asks` (what the first call says), `on`, `byHand`, `ended` or `queue`, a
// talk with all that waits on you, whose window is taller (call.rs `QUEUE_MORE`): PREVIEW_SIZE=344,320.
//   PREVIEW_INIT=scripts/preview/call-init.js scripts/preview.sh call
(function () {
  var shows = window.__CALL_SHOWS__ || 'on';
  var plan = { with: 'bot:b1', name: 'Kestrel release', bot: true, face: { emoji: '🦅', name: 'Eagle' }, account: 'codex-northwind', audioGoesTo: 'OpenAI' };
  ['codealong.callToldAll.OpenAI', 'codealong.callToldQueue.OpenAI'].forEach(function (key) {
    if (shows !== 'asks') localStorage.setItem(key, '1');
    else localStorage.removeItem(key);
  });
  var track = { enabled: true, stop: function () {} };
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: function () { return Promise.resolve({ getTracks: function () { return [track]; }, getAudioTracks: function () { return [track]; } }); } } });
  window.RTCPeerConnection = function () {
    var pc = new EventTarget();
    pc.iceGatheringState = 'complete';
    pc.addTrack = pc.createDataChannel = pc.close = function () {};
    pc.createOffer = function () { return Promise.resolve({ type: 'offer', sdp: 'offer' }); };
    pc.setLocalDescription = function (d) { pc.localDescription = d; return Promise.resolve(); };
    pc.setRemoteDescription = function () { return Promise.resolve(); };
    return pc;
  };
  var lines = [
    { mine: true, text: 'How’s the release looking?', saying: false },
    { mine: false, text: 'Every check passed and the notes are written. It asks whether to hold it for the settings page.', saying: false },
    { mine: true, text: 'Hold it until tomorrow', saying: true },
  ];
  var call = Object.assign({}, plan, { id: 'c1', startedAt: Date.now() - 134e3, phase: 'listening', waitsFor: null, lines: lines, ended: false, whyEnded: null });
  if (shows === 'byHand') Object.assign(call, { phase: 'byHand', waitsFor: 'It needs your approval: npm publish' });
  if (shows === 'queue') {
    var act = function (id, label, leftMs) { return { id: id, label: label, key: '', forMs: 8000, leftMs: leftMs, held: true, at: Date.now() }; };
    var talk = { with: 'queue', name: 'Your queue', bot: false, face: null };
    Object.assign(plan, talk);
    Object.assign(call, talk, {
      queue: { at: 'pr', title: 'Retry webhooks once', left: 6, dealt: 3, asked: [], opened: 0, open: null, acts: [act('a1', 'Tell Invoice totals: Yes, round them per line and say so in the notes', 1500), act('a2', 'Merge #409, Retry webhooks once', 5000)] },
      lines: [
        { mine: false, text: 'Retry webhooks once is ready to merge: it’s approved and its checks pass.', saying: false },
        { mine: true, text: 'Merge it', saying: false },
        { mine: false, text: 'Merging it. Say cancel to stop it.', saying: true },
      ],
    });
  }
  mockInvoke({ call_asked: plan.with, call_plan: function () { return plan; }, call_start: function () { return { sdp: 'answer', call: call }; }, call_alive: true });
  if (shows === 'ended') setTimeout(function () { window.__emit('call', Object.assign({}, call, { ended: true, whyEnded: 'nobody had said anything for 3 minutes' })); }, 800);
})();
