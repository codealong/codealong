// Checks the call window (ui/Call.tsx, preview.sh's call view): that the first call says where what
// you say goes, all of it readable in the window, and that its microphone isn't asked for before you
// go on; then the call as the engine tells it: who with, what they're doing, the clock, the latest of
// what's said in sight as more comes, yours told from the voice's; Mute and Hang up whole in the
// window whatever it shows; and why a call ended, which stays to be read. Then a talk with all that
// waits on you, in its taller window: the one it's on and how many are left, and what it's about to
// do, each whole with its Cancel, the captions still in sight over two of them.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh call '' scripts/preview/call-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark scripts/preview.sh call '' scripts/preview/call-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SIZE=344,320 scripts/preview.sh call '' scripts/preview/call-check.js
(function () {
  localStorage.removeItem('codealong.callToldAll.OpenAI');
  localStorage.removeItem('codealong.callToldQueue.OpenAI');
  var plan = { with: 'bot:b1', name: 'Kestrel release', bot: true, face: { emoji: '🦅', name: 'Eagle' }, account: 'codex-northwind', audioGoesTo: 'OpenAI' };
  var asked = 0;
  // Nobody's microphone and no provider: enough of both for the page to place a call.
  var track = { enabled: true, stop: function () {} };
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: function () { asked++; return Promise.resolve({ getTracks: function () { return [track]; }, getAudioTracks: function () { return [track]; } }); } } });
  window.RTCPeerConnection = function () {
    var pc = new EventTarget();
    pc.iceGatheringState = 'complete';
    pc.addTrack = pc.createDataChannel = pc.close = function () {};
    pc.createOffer = function () { return Promise.resolve({ type: 'offer', sdp: 'offer' }); };
    pc.setLocalDescription = function (d) { pc.localDescription = d; return Promise.resolve(); };
    pc.setRemoteDescription = function () { return Promise.resolve(); };
    return pc;
  };
  var now = Object.assign({}, plan, { id: 'c1', startedAt: Date.now() - 64e3, phase: 'listening', waitsFor: null, lines: [], ended: false, whyEnded: null });
  mockInvoke({
    call_asked: 'bot:b1',
    call_plan: function () { return plan; },
    call_start: function () { return { sdp: 'answer', call: now }; },
    call_alive: true,
    call_end: null,
    close_call: null,
    call_queue: null,
  });
  var card = function () { return q('.ca-call'); };
  var text = function () { return card() ? card().textContent : ''; };
  var button = function (name) { return all('button', card()).filter(function (b) { return b.getAttribute('aria-label') === name || b.textContent.trim() === name; })[0]; };
  // How far any of the card's own parts, or the card itself, is out of what shows it, in px.
  var cut = function (el, by) {
    var a = el.getBoundingClientRect();
    var b = by.getBoundingClientRect();
    return Math.round(Math.max(0, b.left - a.left, a.right - b.right, b.top - a.top, a.bottom - b.bottom));
  };
  var goes = function (over, shown, what) { window.__emit('call', Object.assign({}, now, over)); return until(shown, 3000, what); };
  var line = function (mine, words, saying) { return { mine: mine, text: words, saying: !!saying }; };
  var LONG = 'The release is ready to go: every check passed, the notes are written, and the only thing left is whether to hold it for the settings page.';

  until(function () { return /What you say goes to OpenAI/.test(text()); }, 20000, 'where it goes')
    .then(function () {
      var words = q('.ca-call-words', card());
      check('the first call says where your voice goes, and whose plan it uses', /codex-northwind’s plan/.test(text()), text());
      check('all of it is readable without scrolling', words.scrollHeight <= words.clientHeight + 1, words.scrollHeight + ' in ' + words.clientHeight);
      check('Not now and Talk are whole in the card', cut(button('Not now'), card()) === 0 && cut(button('Talk'), card()) === 0);
      check('nothing asked for the microphone', asked === 0, String(asked));
      button('Talk').click();
      return until(function () { return /Listening/.test(text()); }, 5000, 'the call');
    })
    .then(function () {
      check('it asks for the microphone once you go on', asked === 1, String(asked));
      check('it says who with, and for how long', /Kestrel release/.test(text()) && /1:0\d/.test(text()), text());
      return goes({ phase: 'working', lines: [line(true, 'How’s the release looking?'), line(false, 'I’ve asked it.'), line(false, LONG), line(true, 'Hold it for the', true)] }, function () { return /Hold it for the/.test(text()); }, 'what’s said');
    })
    .then(function () {
      var lines = all('.ca-live-line', card());
      var last = lines[lines.length - 1];
      check('it says they’re at work', /Working on it/.test(text()), text());
      check('the latest words are in sight', cut(last, q('.ca-live-window', card())) === 0, String(cut(last, q('.ca-live-window', card()))));
      check('yours are told from the voice’s by color', getComputedStyle(lines[0]).color !== getComputedStyle(lines[2]).color);
      var yours = getComputedStyle(lines[0]).color;
      window.__emit('call', Object.assign({}, now, { phase: 'working', lines: [line(true, 'How’s the release looking?'), line(true, 'Hold it for the settings page.')] }));
      return until(function () { return /Hold it for the settings page/.test(text()); }, 3000, 'your line settled').then(function () { return yours; });
    })
    .then(function (yours) {
      var settled = all('.ca-live-line', card()).pop();
      check('the latest line keeps your color once it has settled', getComputedStyle(settled).color === yours, getComputedStyle(settled).color + ' not ' + yours);
      check('Mute and End are whole in the card', cut(button('Mute'), card()) === 0 && cut(button('End'), card()) === 0);
      return goes({ phase: 'byHand', waitsFor: 'It needs your approval: Bash · npm publish --access public --tag latest' }, function () { return /needs your approval/.test(text()); }, 'what it waits on');
    })
    .then(function () {
      check('what it waits on is cut short in its line, whole in its tooltip', cut(q('.ca-call-says', card()), card()) === 0 && /--tag latest/.test(q('.ca-call-says', card()).title));
      button('Mute').click();
      return until(function () { return /You’re muted/.test(text()); }, 3000, 'muted');
    })
    .then(function () {
      check('muted, the microphone is off', track.enabled === false);
      return goes({ ended: true, whyEnded: 'nobody had said anything for 3 minutes' }, function () { return /Ended: nobody/.test(text()); }, 'why it ended');
    })
    .then(function () { return wait(1500); })
    .then(function () {
      check('why it ended stays to be read', /Ended: nobody had said anything for 3 minutes\./.test(text()) && calls('close_call').length === 0, text());
      button('Close').click();
      return until(function () { return calls('close_call').length === 1 && !card(); }, 3000, 'the window put away');
    })
    .then(function () {
      check('Close puts the window away', true);
      if (window.innerHeight < 300) return;
      Object.assign(plan, { with: 'queue', name: 'Your queue', bot: false, face: null });
      Object.assign(now, plan, { id: 'c2', ended: false, whyEnded: null, lines: [line(false, 'It’s ready to merge.'), line(true, 'Merge it')] });
      window.__emit('call-open', 'queue');
      var act = function (id, label) { return { id: id, label: label, key: '', forMs: 8000, leftMs: 4000, held: true, at: Date.now() }; };
      return until(function () { return /What you say goes to OpenAI/.test(text()); }, 5000, 'where it goes')
        .then(function () {
          var words = q('.ca-call-words', card());
          check('the first talk with the queue says what more of yours goes', /what waits on you as you go through it/.test(text()) && words.scrollHeight <= words.clientHeight + 1, text());
          button('Talk').click();
          return until(function () { return /Listening/.test(text()); }, 5000, 'the talk');
        })
        .then(function () { return goes({ queue: { at: 'k', title: 'Retry webhooks once', left: 6, dealt: 3, asked: [], opened: 0, open: null, acts: [act('a1', 'Tell Invoice totals: ' + LONG), act('a2', 'Merge #409, Retry webhooks once')] } }, function () { return all('.ca-callact', card()).length === 2; }, 'what it’s about to do'); })
        .then(function () {
          check('it says which one it’s on, and how many are left', /Retry webhooks once6 left/.test(q('.ca-call-on', card()).textContent), q('.ca-call-on', card()).textContent);
          check('each thing about to happen is whole, its Cancel with it', all('.ca-callact, .ca-callact-cancel', card()).every(function (b) { return cut(b, card()) === 0; }));
          check('what’s said is still in sight, and End', cut(all('.ca-live-line', card()).pop(), q('.ca-live-window', card())) === 0 && cut(button('End'), card()) === 0, String(cut(all('.ca-live-line', card()).pop(), q('.ca-live-window', card()))));
          all('.ca-callact-cancel', card())[1].click();
          return until(function () { return calls('call_queue').length === 1; }, 3000, 'Cancel');
        })
        .then(function () {
          var ask = calls('call_queue')[0][1].ask;
          check('Cancel stops the one it’s on', ask.call === 'c2' && ask.cancel === 'a2', JSON.stringify(ask));
        });
    })
    .then(done)
    .catch(stopped);
})();
