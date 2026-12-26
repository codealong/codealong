// Checks how what comes into an open conversation settles (SessionThread.tsx, slide.ts). A new step
// read as its session's record grows, with no board to say so, slides what's in view up by as far
// as the end went, for as long as the build's --dur-base, and the view is at its end at once; with
// the view scrolled up nothing slides, and it stays. A message you send slides in the same way,
// and once its record has it the same row says when, its bubble the element it was, never two of it
// nor none. Another session and back, the conversation is there at once, before its record is read
// again, at its end, with nothing sliding.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh sessions '' scripts/preview/thread-slide-check.js
// @fixture-run: PREVIEW_WAIT=60000 PREVIEW_SCHEME=dark PREVIEW_GLASS=1 scripts/preview.sh sessions '' scripts/preview/thread-slide-check.js
(function () {
  localStorage.setItem('codealong.project', 'All projects');
  localStorage.setItem('codealong.view', 'sessions');
  var now = Date.now();
  var picked = null;
  var other = null;
  // What its record has, and a read of it held back (`hold`), as a busy Mac's.
  var record = [];
  for (var i = 0; i < 12; i++) {
    record.push({ at: now - (60 - i * 2) * 60e3, kind: 'you', text: 'Northwind step ' + i, failed: false, cursor: record.length + 1, n: 0 });
    record.push({ at: now - (59 - i * 2) * 60e3, kind: 'agent', text: 'Done with step ' + i + '.\n\nThe importer reads each row, checks it and writes it back.', failed: false, cursor: record.length + 1, n: 0 });
  }
  var hold = false;
  var held = [];
  var page = function (from) { return JSON.parse(JSON.stringify({ items: record.slice(from), before: null, after: record.length })); };
  var answers = function (from) {
    if (!hold) return Promise.resolve(page(from));
    return new Promise(function (r) { held.push(function () { r(page(from)); }); });
  };
  var real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = function (cmd, args, options) {
    var mine = picked && (args || {}).key === picked.key;
    if (mine && cmd === 'session_page') return answers(0);
    if (mine && cmd === 'session_newer') return answers(args.after);
    if (mine && cmd === 'session_stream') return Promise.resolve(null);
    if (mine && cmd === 'send_to_session') return Promise.resolve({ message: 'Sent.', opened: false });
    var p = real(cmd, args, options);
    if (cmd !== 'get_board') return p;
    return p.then(function (board) {
      board.lanes.forEach(function (l) {
        l.sessions.forEach(function (s) {
          if (s.status === 'needs' || s.status === 'error' || s.status === 'unread' || s.status === 'working') s.status = 'idle';
          if (l.hidden || l.device || s.visitor || s.archived || s.harness !== 'claude') return;
          if (!picked) picked = { key: s.key, lane: l.id };
          else if (!other && s.key !== picked.key) other = { key: s.key, lane: l.id };
          if (s.key === picked.key) Object.assign(s, { title: 'Slide', statusSince: now - 60e3, lastActivity: now - 60e3, lastPromptAt: now - 60e3, live: true, hosted: true, asks: false, suggestions: undefined });
        });
      });
      return board;
    });
  };
  // Each slide asked for: the element, from where, for how long.
  var slid = [];
  var animate = Element.prototype.animate;
  Element.prototype.animate = function (frames, timing) {
    var run = animate.call(this, frames, timing);
    if (this.parentElement === thread()) slid.push({ from: parseFloat((/translateY\((.*)px\)/.exec(frames[0].transform || '') || [])[1]), ms: timing.duration, run: run });
    return run;
  };
  var rowOf = function (s) { return q('#row-' + CSS.escape(s.lane + '::' + s.key)); };
  var pick = function (s) { rowOf(s).dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); };
  var thread = function () { return q('.ca-sessinsp .ca-thread'); };
  var gap = function () { var el = thread(); return el.scrollHeight - el.scrollTop - el.clientHeight; };
  var says = function (text) { return all('.ca-thread-said', thread()).filter(function (r) { return r.textContent.indexOf(text) >= 0; }); };
  var rest = function () { slid.forEach(function (s) { s.run.finish(); }); slid = []; };
  var write = function (kind, text) {
    record.push({ at: Date.now(), kind: kind, text: text, failed: false, cursor: record.length + 1, n: 0 });
    window.__emit('record-grew', { key: picked.key });
  };

  until(function () { return picked && other && rowOf(picked) && rowOf(other); }, 20000, 'the sessions')
    .then(function () {
      pick(picked);
      return until(function () { return thread() && says('Done with step 11').length === 1; }, 8000, 'the conversation');
    })
    .then(function () { return wait(150); })
    .then(function () {
      check('it opens at its end, with nothing sliding', gap() < 2 && slid.length === 0, gap() + ' ' + slid.length);
      write('agent', 'And the exporter too.\n\nIt writes what the importer read.');
      return until(function () { return says('And the exporter too').length === 1; }, 5000, 'the new step');
    })
    .then(function () {
      check('a new step is read as the record grows, and slides in', slid.length > 0 && slid.every(function (s) { return s.from > 10 && s.from === slid[0].from; }), JSON.stringify(slid.map(function (s) { return s.from; })));
      check('for as long as the build has it', slid.length > 0 && slid[0].ms === 180, String(slid[0] && slid[0].ms));
      rest();
      check('to the end', gap() < 2, String(gap()));
      // Nudged up and back down to the end as a tall one slides in, it goes on following.
      document.documentElement.style.setProperty('--dur-base', '60s');
      write('agent', 'A tall one.\n\nThe importer reads each row.\n\nIt checks it and writes it back.');
      return until(function () { return says('A tall one').length === 1 && slid.length > 0; }, 5000, 'a tall step');
    })
    .then(function () {
      var el = thread();
      el.scrollTop -= 30;
      el.dispatchEvent(new Event('scroll'));
      check('a scroll as it slides has it rest', slid.every(function (s) { return s.run.playState === 'idle'; }), slid.map(function (s) { return s.run.playState; }).join(' '));
      slid = [];
      el.scrollTop = el.scrollHeight;
      el.dispatchEvent(new Event('scroll'));
      write('agent', 'And a short one.');
      return until(function () { return says('And a short one').length === 1; }, 5000, 'a short step');
    })
    .then(function () {
      document.documentElement.style.removeProperty('--dur-base');
      rest();
      check('and back at the end it goes on following', gap() < 2, String(gap()));
      thread().scrollTop -= 200;
      return wait(150);
    })
    .then(function () {
      var top = thread().scrollTop;
      write('agent', 'One more while you read back.');
      return until(function () { return says('One more while').length === 1; }, 5000, 'another step').then(function () {
        check('scrolled up, nothing slides and it stays', slid.length === 0 && Math.abs(thread().scrollTop - top) < 1, slid.length + ' ' + top + ' > ' + thread().scrollTop);
        thread().scrollTop = thread().scrollHeight;
        return wait(150);
      });
    })
    .then(function () {
      var box = q('.ca-sessinsp .ca-composer:not(.is-approval) textarea');
      type(box, 'Now the atlas docs');
      key(box, { key: 'Enter' });
      return until(function () { return says('Now the atlas docs')[0]; }, 3000, 'the message');
    })
    .then(function (row) {
      window.__row = row;
      window.__bubble = q('.ca-thread-you', row);
      check('a message you send slides in too, faint', row.classList.contains('is-ahead') && slid.length > 0, row.className + ' ' + slid.length);
      rest();
      return until(function () { return /Sent/.test(row.textContent); }, 3000, 'Sent');
    })
    .then(function () {
      // In its record a while after: it's there all the while, once.
      return wait(400).then(function () {
        check('it stays until its record has it', says('Now the atlas docs').length === 1 && says('Now the atlas docs')[0] === window.__row);
        write('you', 'Now the atlas docs');
        return until(function () { return !q('.ca-thread .is-ahead'); }, 5000, 'it read back');
      });
    })
    .then(function () {
      var rows = says('Now the atlas docs');
      check('and then the same row says when', rows.length === 1 && rows[0] === window.__row && q('.ca-thread-you', rows[0]) === window.__bubble, rows.length + ' ' + (rows[0] === window.__row));
      rest();
      pick(other);
      return until(function () { return !says('Now the atlas docs').length; }, 5000, 'the other session');
    })
    .then(function () {
      hold = true;
      pick(picked);
      return until(function () { return thread() && says('Now the atlas docs').length === 1; }, 3000, 'it back before its read');
    })
    .then(function () {
      check('back, it’s there before its record is read again, at its end, nothing sliding', held.length > 0 && gap() < 2 && slid.length === 0, held.length + ' ' + gap() + ' ' + slid.length);
      hold = false;
      held.splice(0).forEach(function (f) { f(); });
      return wait(200);
    })
    .then(function () {
      check('and stays as it was once it is', gap() < 2 && says('Now the atlas docs').length === 1 && says('Northwind step 0').length === 1, String(gap()));
    })
    .then(done)
    .catch(stopped);
})();
