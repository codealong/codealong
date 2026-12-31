// Checks going from one of the quick panel's menus to another (Quick.tsx, Picker.tsx): a press on
// another menu's button closes the open one and opens that one, with the keyboard in its filter,
// even when the click comes before the next frame, when the closed menu hands focus back to the
// prompt; and a press on its own button closes it. The repo menu's foot goes on to the project
// menu, and a project picked there is said over the list, a press on which brings the menu back;
// and every menu of the box is within the card, the widest too, under a prompt at its tallest.
// @fixture-run: PREVIEW_WAIT=60000 scripts/preview.sh quick '' scripts/preview/quick-menus-check.js
(function () {
  localStorage.setItem('codealong.quick.project', 'All projects');
  var input = function () { return q('.ca-quick-input textarea'); };
  var worktree = function () { return all('.ca-quick-chip').filter(function (b) { return /Repo \(⌘T\)/.test(b.title); })[0]; };
  var press = function (el) {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1 }));
    el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 }));
  };
  var filter = function () { return q('.ca-picker-filter'); };
  var repoAt = null;
  var picked;

  say('quick menus check: waiting for the panel');
  until(function () { return !!input() && !!worktree() && !worktree().disabled; }, 20000, 'the menus')
    .then(function () {
      key(window, { key: 'p', code: 'KeyP', metaKey: true });
      return until(function () { return filter() && filter().placeholder === 'Project'; }, 3000, 'the project menu');
    })
    .then(function () {
      // The press and the click in one go, before a frame: the project menu's close asks for the
      // prompt's focus on the next one, after the repo menu has opened.
      var chip = worktree();
      press(chip);
      chip.click();
      return wait(150);
    })
    .then(function () {
      var open = all('.ca-picker');
      check('one menu is open, the repo menu', open.length === 1 && !!filter() && filter().placeholder === 'Repo, a worktree by name, or a folder’s path', open.length + ' open');
      check('with the keyboard in its filter', document.activeElement === filter(), document.activeElement ? document.activeElement.className : 'nothing');
      var before = input().value;
      type(filter(), 'zzqx');
      check('so what’s typed filters it, and the prompt keeps its text', input().value === before && /Nothing matches/.test(q('.ca-picker').textContent), q('.ca-picker').textContent);
      var chip = worktree();
      press(chip);
      chip.click();
      return wait(150);
    })
    .then(function () {
      check('a press on its own button closes it', all('.ca-picker').length === 0, all('.ca-picker').length + ' open');
      // Each lit as it is under the pointer, the selected row lit under them.
      var under = q('.ca-quick-row').getBoundingClientRect().top;
      var over = q('.ca-quick-box').getBoundingClientRect().bottom;
      var clear = all('.ca-quick-scope > button').map(function (b) { var at = b.getBoundingClientRect(); return [at.top - over, under - at.bottom].map(Math.round); });
      check('the buttons at the list’s head are clear of the box over them and the row under them', clear.length === 2 && clear.every(function (c) { return c[0] >= 4 && c[1] >= 4; }), JSON.stringify(clear));
      check('the list says it’s in all projects, with no way back to them', quickBox.project() === 'All projects' && !q('.ca-quick-scope-all'), quickBox.project());
      worktree().click();
      return until(function () { return !!q('.ca-picker-foot .ca-quick-chip'); }, 3000, 'the project at the repo menu’s foot');
    })
    .then(function () {
      var foot = q('.ca-picker-foot .ca-quick-chip');
      repoAt = q('.ca-picker').getBoundingClientRect();
      check('the repo menu’s foot says the project', foot.textContent === 'All projects', foot.textContent);
      press(foot);
      foot.click();
      return until(function () { return filter() && filter().placeholder === 'Project'; }, 3000, 'the project menu from the repo menu');
    })
    .then(function () {
      var at = q('.ca-picker').getBoundingClientRect();
      check('it opens where the repo menu was', Math.abs(at.left - repoAt.left) < 1 && Math.abs(at.top - repoAt.top) < 1 && all('.ca-picker').length === 1, JSON.stringify([at.left - repoAt.left, at.top - repoAt.top]));
      picked = all('.ca-picker-opt')[0];
      var name = q('.ca-picker-title', picked).textContent;
      picked.click();
      return until(function () { return quickBox.project() === name; }, 3000, 'the list saying it’s in ' + name);
    })
    .then(function () {
      var scope = q('.ca-quick-scope .ca-quick-project');
      press(scope);
      scope.click();
      return until(function () { return filter() && filter().placeholder === 'Project'; }, 3000, 'the project menu from the list').then(function () {
        var menu = q('.ca-picker').getBoundingClientRect();
        var chip = scope.getBoundingClientRect();
        var card = q('.ca-quick').getBoundingClientRect();
        check('it opens under the button, in the card', menu.top >= chip.bottom && menu.top - chip.bottom < 16 && menu.right <= card.right && menu.bottom <= card.bottom, JSON.stringify([menu.top - chip.bottom, card.right - menu.right, card.bottom - menu.bottom]));
        press(scope);
        scope.click();
        return wait(150);
      });
    })
    .then(function () {
      check('a press on the button again closes it', !q('.ca-picker'));
      var head = q('.ca-quick-glabel');
      var row = head && head.parentElement.querySelector('.ca-quick-row');
      if (row) check('the first row has its whole width', row.getBoundingClientRect().right > q('.ca-quick-scope').getBoundingClientRect().right - 1, row.getBoundingClientRect().right + ' / ' + q('.ca-quick-scope').getBoundingClientRect().right);
      q('.ca-quick-scope-all').click();
      return until(function () { return quickBox.project() === 'All projects'; }, 3000, 'its × going back to all projects');
    })
    .then(function () {
      check('its × goes back to all projects', !q('.ca-quick-scope-all'), quickBox.project());
    })
    .then(function () {
      type(input(), new Array(20).join('A long prompt, with the steps that show what goes wrong.\n'));
      return wait(200);
    })
    .then(function () {
      var card = q('.ca-quick').getBoundingClientRect();
      var out = [];
      var each = ['s', 'p', 't', 'b', 'd', 'l'].map(function (letter) {
        return function () {
          key(window, { key: letter, code: 'Key' + letter.toUpperCase(), metaKey: true });
          return wait(150).then(function () {
            var menu = q('.ca-picker');
            if (!menu) return null;
            var at = menu.getBoundingClientRect();
            if (at.left < card.left || at.right > card.right || at.bottom > card.bottom || at.height < 120) out.push('⌘' + letter.toUpperCase() + ' ' + [at.left, at.right, at.bottom, at.height].map(Math.round).join(' '));
            key(window, { key: 'Escape' });
            return wait(100);
          });
        };
      });
      return each.reduce(function (p, f) { return p.then(f); }, Promise.resolve()).then(function () {
        check('under a prompt at its tallest each menu is within the card', out.length === 0, out.join(' | ') + ' in ' + [card.left, card.right, card.bottom].map(Math.round).join(' '));
      });
    })
    .then(done)
    .catch(stopped);
})();
