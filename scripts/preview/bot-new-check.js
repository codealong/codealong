// Checks New bot's page (BotNew.tsx, botJobs.ts): it asks what the bot should take care of, with jobs
// to start from; one picked fills in its name, face, instructions and when it runs, each to change,
// and Make bot makes it with the schedule that wakes it and a first run, in one operation
// (bots/make.rs). Words of your own hold the jobs off until the box is cleared, a bot with no
// schedule says it does nothing by itself, the time offered follows how often, and Keep watch
// makes an orchestrator, whose watch is what wakes it. From words of your own, Fill in the rest works
// it all out (bots/draft.rs), and a question it asks has it worked out again by your answer. The rest of its settings are put away under
// All settings.
// @fixture-run: scripts/preview.sh sessions '' scripts/preview/bot-new-check.js
(function () {
  window.__BOTS__ = {};
  localStorage.setItem('codealong.project', 'All projects');
  var dialog = function () { return q('.ca-botdlg'); };
  var box = function () { return q('textarea[aria-label="What it should take care of"]', dialog()); };
  var name = function () { return q('input.ca-botdlg-name', dialog()); };
  var job = function (said) { return all('.ca-botnew-job', dialog()).filter(function (b) { return q('strong', b).textContent === said; })[0]; };
  var often = function () { return q('select[aria-label="When it runs"]', dialog()); };
  var shows = function () { var e = q('.ca-botdlg-face .ca-emblem', dialog()); return e ? e.textContent : ''; };
  var firstRun = function () { return all('.ca-botform-when input[type="checkbox"]', dialog())[0]; };
  var button = function (said) { return all('button', dialog()).filter(function (b) { return b.textContent.trim() === said; })[0]; };
  var asks = function () { return q('.ca-botnew-asks', dialog()); };
  var make = function () { return all('button[type="submit"]', dialog()).filter(function (b) { return b.textContent.trim() === 'Make bot'; })[0]; };
  var made = function () { return sent('bot_op').map(function (a) { return a.op; }).filter(function (o) { return o.op === 'make'; }); };
  var write = function (el, text) {
    var Proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement : el.tagName === 'SELECT' ? HTMLSelectElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(Proto.prototype, 'value').set.call(el, text);
    el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  };
  var open = function () {
    q('.ca-side-newbot').click();
    return until(function () { return dialog() && box(); }, 5000, 'New bot’s page');
  };
  say('new bot check: waiting for the sidebar');
  until(function () { return q('.ca-side-newbot'); }, 20000, 'New bot in the sidebar')
    .then(open)
    .then(function () {
      check('it asks for the job first', document.activeElement === box() && /What should it take care of/.test(dialog().textContent));
      check('nothing to make yet', make().disabled);
      check('the rest of its settings are put away', !q('.ca-botform-all', dialog()).open && !!q('.ca-botform-all .ca-botdlg-takes', dialog()));
      job('Morning brief').click();
      return until(function () { return name().value === 'Morning brief'; }, 3000, 'the job filled in');
    })
    .then(function () {
      check('its face, its instructions and its time come with it', shows() === '☀️' && /what needs me today/.test(box().value) && often().value === 'weekdays', [shows(), often().value, box().value.slice(0, 60)].join(' | '));
      check('a first run is part of it', firstRun().checked);
      write(often(), 'weekly');
      return until(function () { return q('select[aria-label="On which day"]', dialog()); }, 3000, 'a day to pick for every week');
    })
    .then(function () {
      write(q('select[aria-label="On which day"]', dialog()), 'thu');
      write(q('input[type="time"]', dialog()), '08:30');
      return until(function () { return sent('schedule_times').some(function (a) { return a.rule === 'thu 8:30'; }); }, 3000, 'the new time read back');
    })
    .then(function () {
      make().click();
      return until(function () { return made().length === 1 && !dialog(); }, 5000, 'the bot made');
    })
    .then(function () {
      var op = made()[0];
      check('made with its schedule and its first run', op.bot.name === 'Morning brief' && op.bot.emoji === '☀️' && op.wakes.length === 1 && op.wakes[0].rule === 'thu 8:30' && /first run/.test(op.first), JSON.stringify(op));
      check('and never told to ask first', !op.bot.asksFirst, JSON.stringify(op.bot));
      return open();
    })
    .then(function () {
      write(box(), 'Tell me when the Kestrel build breaks');
      return until(function () { return job('Morning brief').disabled; }, 3000, 'the jobs held off');
    })
    .then(function () {
      check('with no schedule it says so', often().value === 'never' && /does nothing by itself/.test(dialog().textContent) && !firstRun().checked);
      check('it wants a name', make().disabled);
      write(box(), '');
      return until(function () { return !job('Morning brief').disabled; }, 3000, 'the jobs back');
    })
    .then(function () {
      // Offered only while no bot keeps watch over everything.
      if (!job('Keep watch')) return note('a bot keeps watch over All projects here, so Keep watch isn’t offered');
      job('Keep watch').click();
      return until(function () { return name().value === 'Orchestrator' && shows() === '🧭'; }, 5000, 'an orchestrator filled in').then(function () {
        check('its watch wakes it', /When something needs a look/.test(often().selectedOptions[0].textContent) && !firstRun(), often().selectedOptions[0].textContent);
        job('Watch a page').click();
        return until(function () { return name().value === 'Watch a page'; }, 3000, 'another job in its place');
      }).then(function () {
        check('nothing of the watch is left', q('select[aria-label="What it keeps watch over"]', dialog()).value === '' && /The page: $/.test(box().value), box().value.slice(-30));
      });
    })
    .then(function () {
      // Words of your own have the rest worked out from them, a question with it.
      write(box(), '');
      write(box(), 'keep an eye on our pricing vs competitors');
      return until(function () { return button('Fill in the rest'); }, 3000, 'Fill in the rest under words of your own');
    })
    .then(function () {
      button('Fill in the rest').click();
      return until(function () { return name().value === 'Pricing watch' && often().value === 'weekdays'; }, 5000, 'the rest filled in');
    })
    .then(function () {
      check('its instructions are in the box, its face on it', /closest competitors/.test(box().value) && shows() === '🏷️', [shows(), box().value.slice(0, 80)].join(' | '));
      check('it asks which competitors, its best guess marked', /Which competitors/.test(asks().textContent) && /Recommended/.test(q('.ca-question-choice', asks()).textContent), asks().textContent);
      write(q('.ca-question-own', asks()), 'Atlas and Kestrel');
      return until(function () { return !button('Use my answer').disabled; }, 3000, 'an answer to use');
    })
    .then(function () {
      button('Use my answer').click();
      return until(function () { return /Atlas and Kestrel/.test(box().value) && !asks(); }, 5000, 'worked out again by it');
    })
    .then(function () {
      check('from your own words', sent('draft_bot')[1].ask.words === 'keep an eye on our pricing vs competitors' && sent('draft_bot')[1].ask.answers[0].answer === 'Atlas and Kestrel', JSON.stringify(sent('draft_bot')[1]));
      button('Back to your words').click();
      return until(function () { return box().value === 'keep an eye on our pricing vs competitors'; }, 3000, 'your words back');
    })
    .then(function () { done(); }, stopped);
})();
