// Checks a schedule whose shell commands an agent gave it, which wait for you (the engine's
// schedules/asks.rs, ScheduleAsk.tsx): the card of the session that asked says what the schedule is,
// where and when it runs, and each command whole, one card for a watch and a check, with Allow and
// Deny and no Always; its row and panel say it waits, with the panel's own Allow in place of its
// switch and no Run now; and an answer there goes to the engine by the ask's id.
// @fixture-run: PREVIEW_INIT=scripts/preview/schedules-ask-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/schedules-ask-check.js
// @fixture-run: PREVIEW_SCHEME=dark PREVIEW_INIT=scripts/preview/schedules-ask-init.js PREVIEW_WAIT=40000 scripts/preview.sh sessions '' scripts/preview/schedules-ask-check.js
(async function () {
  var press = function (el) { el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 })); };
  var texts = function (els) { return els.map(function (e) { return e.textContent.trim(); }); };
  var card = function () { return q('.ca-composer.is-approval'); };
  var commandsIn = function (el) { return all('.ca-schedask-commands > div', el).map(function (d) { return [(q('.ca-label', d) || {}).textContent, q('.ca-approval-input', d).textContent]; }); };
  var fits = function (el) { return el.scrollWidth <= el.clientWidth + 1; };
  try {
    var one = await until(function () { return q('.ca-schedask-line') && card(); }, 20000, 'the card of a schedule’s one command');
    check('its head says what it asks', q('.ca-approval-head', one).textContent.indexOf('Run on a schedule') >= 0, q('.ca-approval-head', one).textContent);
    check('it says the schedule and when it runs', q('.ca-schedask-line', one).textContent === 'Prune merged branches · Every day at 9:10', q('.ca-schedask-line', one).textContent);
    check('its one command has no label', commandsIn(one).length === 1 && commandsIn(one)[0][0] === undefined && commandsIn(one)[0][1].indexOf('--older-than 14d') > 0, JSON.stringify(commandsIn(one)));
    check('it says where it runs, as you', q('.ca-composer-note', one).textContent === 'In ~/projects/northwind-app-invoices, as you, outside any sandbox. Its runs don’t ask again.', q('.ca-composer-note', one).textContent);
    var buttons = texts(all('.ca-composer-foot button', one)).join(' | ');
    check('it offers Allow and Deny, and no Always', /Allow/.test(buttons) && /Deny/.test(buttons) && !/Always|Accept all/.test(buttons), buttons);

    press(q('[id$="::' + window.__ASKS__.on['s-ask-two'] + '"]'));
    var two = await until(function () { var l = q('.ca-schedask-line'); return l && /release build/.test(l.textContent) && card(); }, 8000, 'the card of a schedule with two commands');
    check('a watch and a check are one card, each under what it’s for', commandsIn(two).map(function (c) { return c[0]; }).join() === 'Watch,Check before each run', JSON.stringify(commandsIn(two)));
    check('nothing in the card runs past its edge', fits(two), two.scrollWidth + ' > ' + two.clientWidth);

    window.__emit('reveal', { kind: 'view', view: 'schedules' });
    var row = await until(function () { return all('.ca-schedrow').filter(function (r) { return q('.ca-schedrow-name', r).textContent === 'Once the release build is green'; })[0]; }, 8000, 'its row');
    check('its row says it waits for you', texts(all('.ca-chip', row)).indexOf('Waits for your OK') >= 0, row.textContent);
    press(row);
    var ask = await until(function () { return (q('.ca-schedinsp-name') || {}).textContent === 'Once the release build is green' && q('.ca-schedinsp .ca-schedask'); }, 5000, 'the ask in its panel');
    check('its panel shows the same commands', commandsIn(ask).length === 2 && fits(ask), JSON.stringify(commandsIn(ask)));
    check('it has no switch meanwhile', !q('.ca-schedinsp [role="switch"]') && q('.ca-schedinsp').textContent.indexOf('Waits for your OK') >= 0, q('.ca-schedinsp').textContent.slice(0, 200));
    var run = all('.ca-schedinsp .ca-hotkey').filter(function (b) { return /^Run now/.test(b.textContent); })[0];
    check('Run now waits too', !run || run.disabled || run.getAttribute('aria-disabled') === 'true', run && run.outerHTML);
    all('button', ask).filter(function (b) { return b.textContent.trim() === 'Deny'; })[0].click();
    var sentOp = await until(function () { return last('schedule_op'); }, 3000, 'the answer');
    check('Deny goes to the engine by the ask’s id', sentOp.op.op === 'answer' && sentOp.op.ask === 'schedule-ask-s-ask-two' && sentOp.op.allow === false, JSON.stringify(sentOp));
    done();
  } catch (e) {
    stopped(e);
  }
})();
