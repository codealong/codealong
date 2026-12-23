// Checks that New todo is in the View strip, opening the box flush under it only while you add one
// (Escape puts it away empty), and that a
// todo's title in its panel (TodoPanel.tsx `TitleField`) shows every line it wraps
// to while you type in it, laid over what's under the head, as typed and when the field narrows with
// the words unchanged, so the field fits itself to its width, not only to what's typed; left, the
// head has its one line again (PanelHead.css), and what's under it is reached. It needs frames, so the real clock.
// @fixture-run: PREVIEW_WAIT=30000 PREVIEW_TODOS=scripts/preview/todos-sample.json scripts/preview.sh todo '' scripts/preview/todo-title-fit-check.js
(function () {
  var LONG = 'Cut the board push size in half by sending only what changed since the last push, with the whole board again whenever a device asks for it or a push is refused';
  var row = function (title) {
    return Array.prototype.find.call(document.querySelectorAll('.ca-todorow'), function (r) { return r.querySelector('.ca-todorow-title').textContent.indexOf(title) === 0; });
  };
  var field = function () { return q('.ca-todoinsp-title'); };
  var fits = function (f) { return f.scrollHeight <= f.clientHeight + 1; };
  var says = function (f) { return f.clientHeight + 'px shown of ' + f.scrollHeight + 'px'; };

  say('todo title fit check: waiting for todos');
  until(function () { return row('Cut the board push size'); }, 20000, 'the sample todo with nothing linked')
    .then(function (r) {
      var bar = q('.ca-board > .ca-listbar');
      var add = q('.ca-listbar-add', bar);
      check('New todo is in the strip, with no box in the list until it opens one', !!add && add.textContent === 'New todo' && !q('.ca-todonew'), add ? add.textContent : 'no button');
      add.click();
      return until(function () { return q('.ca-todonew'); }, 3000, 'the box').then(function (box) {
        var gap = Math.abs(box.getBoundingClientRect().top - bar.getBoundingClientRect().bottom);
        check('opened, the box sits flush under the strip with the caret in it', gap <= 1 && document.activeElement === q('input', box), 'gap=' + gap);
        q('input', box).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        return until(function () { return !q('.ca-todonew'); }, 3000, 'the empty box put away');
      }).then(function () {
        r.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
        return until(function () { var f = field(); return f && f.value.indexOf('Cut the board push size') === 0 && f; }, 6000, 'its title');
      });
    })
    .then(function (f) {
      f.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, LONG);
      f.dispatchEvent(new Event('input', { bubbles: true }));
      return wait(300).then(function () { return f; });
    })
    .then(function (f) {
      check('a long title shows every line as it’s typed', f.value === LONG && fits(f), says(f));
      var before = f.clientHeight;
      q('.ca-todoinsp .ca-panelhead-who').style.maxWidth = '130px';
      return wait(500).then(function () { return { f: f, before: before }; });
    })
    .then(function (got) {
      check('and every line once the field narrows, the words the same', fits(got.f) && got.f.clientHeight > got.before, says(got.f) + ', ' + got.before + 'px before');
      q('.ca-todoinsp .ca-panelhead-who').style.maxWidth = '';
      return wait(500).then(function () { return got; });
    })
    .then(function (got) {
      check('and no more than it needs once it widens again', fits(got.f) && got.f.clientHeight === got.before, says(got.f) + ', ' + got.before + 'px at first');
      var under = q('.ca-todoinsp .ca-todoinsp-meta').getBoundingClientRect().top;
      check('laid over what’s under the head, which stays where it was', got.f.getBoundingClientRect().bottom > under && Math.round(q('.ca-todoinsp .ca-panelhead').getBoundingClientRect().height) === 60, 'to ' + got.f.getBoundingClientRect().bottom + ', what’s under it from ' + under);
      got.f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      got.f.blur();
      return wait(300).then(function () {
        var line = q('.ca-todoinsp .ca-panelhead-name > h3');
        check('left, its words are on the head’s one line', getComputedStyle(got.f).opacity === '0' && getComputedStyle(line).visibility === 'visible' && line.getBoundingClientRect().height < 30, line.getBoundingClientRect().height + 'px');
        // As tall as a long title's field is, it's out of the way of what's under the head.
        got.f.style.height = '174px';
        var meta = q('.ca-todoinsp .ca-todoinsp-meta').getBoundingClientRect();
        var at = document.elementFromPoint(meta.left + 20, meta.top + meta.height / 2);
        check('and what’s under the head is reached, not the title', !!at && !!at.closest('.ca-todoinsp-meta'), at && at.outerHTML.slice(0, 90));
      });
    })
    .then(done)
    .catch(stopped);
})();
