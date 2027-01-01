// Checks the unified Board Map layout (Map | Kanban | Canvas in BoardBar) and unified CardFace
// rendering + multi-select parity: clicking Board from Sessions opens Map by default, Map cards
// render via CardFace detail="rich" with zero overlaps, edge labels render above cards, ⌘-click
// and empty-space marquee drag multi-select cards and open SessionPickPanel (also on Kanban and
// Canvas), the action hopper selects an actionable card, Action only fades quiet cards, clicking a
// cluster opens the overview drawer, shelving removes a card through `board_op: remove`, switching
// between multiple boards updates the map, and switching back to Canvas restores CanvasView cleanly.
// @fixture-run: PREVIEW_BOARDS=scripts/preview/boards-everything.json scripts/preview.sh sessions '' scripts/preview/working-set-check.js
// @fixture-run: PREVIEW_BOARDS=scripts/preview/boards-everything.json scripts/preview.sh canvas '' scripts/preview/working-set-check.js
// @fixture-run: PREVIEW_BOARDS=scripts/preview/boards-sample.json scripts/preview.sh canvas '' scripts/preview/working-set-check.js
(function () {
  var layoutBtn = function (label) {
    return all('.ca-boardbar-layout button').filter(function (b) { return b.textContent.trim() === label; })[0];
  };
  var subboards = function () {
    return all('.ca-side .ca-side-subboard:not(.ca-side-newboard)');
  };
  var boardNav = function () {
    return all('.ca-side .ca-nav').filter(function (b) { var l = b.querySelector('.ca-nav-label'); return l && l.textContent === 'Board'; })[0];
  };
  var key = function (k, code) {
    var e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key: k, code: code || k });
    (document.activeElement || document.body).dispatchEvent(e);
    return wait(150);
  };
  var clickCard = function (el, opts) {
    var r = el.getBoundingClientRect();
    var init = Object.assign({ bubbles: true, button: 0, pointerId: 1, clientX: r.left + 20, clientY: r.top + 20 }, opts || {});
    el.dispatchEvent(new PointerEvent('pointerdown', init));
    el.dispatchEvent(new PointerEvent('pointerup', init));
  };

  var fromSessions = localStorage.getItem('codealong.view') === 'sessions';
  var enterMap = fromSessions
    ? until(function () { return boardNav(); }, 10000, 'Board nav in sidebar')
        .then(function (nav) {
          nav.click();
          return until(function () { return q('.ca-ws'); }, 5000, 'Map opened as default Board view');
        })
        .then(function () {
          check('Board opens Map by default instead of Kanban', !!q('.ca-ws') && !q('.ca-kb-col') && !q('.ca-cv'));
        })
    : until(function () { return q('.ca-boardbar-layout'); }, 10000, 'board bar layout switcher')
        .then(function () {
          var mapBtn = layoutBtn('Map');
          check('BoardBar offers Map | Kanban | Canvas switcher', !!mapBtn && !!layoutBtn('Kanban') && !!layoutBtn('Canvas'));
          mapBtn.click();
          return until(function () { return q('.ca-ws'); }, 5000, 'working set map');
        });

  enterMap
    .then(function () {
      var cards = all('.ca-ws-card.ca-cv-card.is-rich');
      var hubs = all('.ca-ws-hub');
      var clusters = all('.ca-ws-cluster');
      check('renders unified CardFace (detail=rich) session cards for the board', cards.length > 0, cards.length + ' cards, ' + hubs.length + ' hubs, ' + clusters.length + ' clusters');
      note('board: ' + (q('.ca-boardbar-name span') ? q('.ca-boardbar-name span').textContent : '?') + ' · ' + cards.length + ' sessions, ' + hubs.length + ' hubs, ' + clusters.length + ' clusters');
      note('clusters: ' + all('.ca-ws-cluster-title').map(function (t) { return t.textContent; }).join(' | '));

      // Verify zero overlapping cards
      var rects = cards.concat(hubs).map(function (el) { return el.getBoundingClientRect(); });
      var overlapCount = 0;
      for (var i = 0; i < rects.length; i++) {
        for (var j = i + 1; j < rects.length; j++) {
          var a = rects[i], b = rects[j];
          if (a.left + 2 < b.right && b.left + 2 < a.right && a.top + 2 < b.bottom && b.top + 2 < a.bottom) overlapCount++;
        }
      }
      check('zero overlapping cards on map', overlapCount === 0, overlapCount + ' overlaps');

      // A card's line has its command as code, on lines as tall as any other's, none cut at the edge
      var sums = all('.ca-ws-card .ca-cv-summary');
      var off = sums.filter(function (s) {
        return s.textContent.indexOf('`') >= 0 || s.scrollWidth > s.clientWidth || s.scrollHeight % parseFloat(getComputedStyle(s).lineHeight) !== 0;
      });
      check('a card’s commands are code, and keep to its lines', off.length === 0 && !!q('.ca-ws-card .ca-cv-summary .ca-ic'), off.map(function (s) { return s.textContent + ' (' + s.scrollWidth + ' by ' + s.scrollHeight + ')'; }).join('; ') || sums.length + ' lines');

      // Hovering a connected card renders readable edge labels in the top layer above all cards
      var findLabeled = function (idx) {
        if (idx >= cards.length) return Promise.resolve(null);
        var card = cards[idx];
        card.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
        card.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
        return wait(40).then(function () {
          if (q('.ca-ws-edge-label')) return card;
          card.dispatchEvent(new PointerEvent('pointerout', { bubbles: true }));
          card.dispatchEvent(new MouseEvent('mouseout', { bubbles: true }));
          return findLabeled(idx + 1);
        });
      };
      return findLabeled(0).then(function (hovered) {
        var labels = all('.ca-ws-edge-label');
        var labelLayer = q('.ca-ws-labels');
        var lastCard = cards[cards.length - 1];
        if (labels.length > 0 && labelLayer && lastCard) {
          var z = parseInt(getComputedStyle(labelLayer).zIndex, 10) || 0;
          var afterCards = !!(lastCard.compareDocumentPosition(labelLayer) & Node.DOCUMENT_POSITION_FOLLOWING);
          // Readable is the size it was designed at (offsetHeight is before the map's zoom), however
          // far the map zoomed out to fit its cards: the board's size mustn't decide this.
          var lr = labels[0].getBoundingClientRect();
          var own = labels[0].offsetHeight;
          check('edge labels render above cards at their own size', z >= 4 && afterCards && own > 0 && lr.height >= own - 0.5, 'z=' + z + ' ' + lr.height.toFixed(1) + 'px of ' + own + 'px at ' + q('.ca-ws-zoom').textContent);
          var at = labels.map(function (l) { return l.getBoundingClientRect(); });
          var covered = at.filter(function (a, i) {
            return at.slice(i + 1).some(function (b) { return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom; });
          }).length;
          check('no edge label covers another', covered === 0, covered + ' of ' + labels.length + ' covered');
        } else {
          check('edge labels render above cards when a connected node is hovered', false, 'no edge label rendered');
        }
        if (hovered) {
          hovered.dispatchEvent(new PointerEvent('pointerout', { bubbles: true }));
          hovered.dispatchEvent(new MouseEvent('mouseout', { bubbles: true }));
        }

        // Action hopper selects an actionable session
        var hop = q('.ca-ws-hop');
        if (hop) {
          hop.click();
          return until(function () { return q('.ca-ws-card.is-selected'); }, 3000, 'selected actionable card').then(function () {
            check('action hopper selects an actionable card', !!q('.ca-ws-card.is-selected'));
          });
        }
        return wait(100);
      });
    })
    .then(function () {
      // ⌘-clicking a second card multi-selects and opens SessionPickPanel; removing one trims back to one
      var cards = all('.ca-ws-card');
      if (cards.length < 2) return wait(50);
      clickCard(cards[0]);
      return wait(50)
        .then(function () {
          clickCard(cards[1], { metaKey: true });
          return until(function () { return q('aside[aria-label="Selected sessions"]'); }, 3000, 'SessionPickPanel on Map multi-select');
        })
        .then(function () {
          check('⌘-click multi-selects cards on Map and opens SessionPickPanel', all('.ca-ws-card.is-selected').length === 2 && all('.ca-pick-row').length === 2, all('.ca-ws-card.is-selected').length + ' selected');
          var leave = q('.ca-pick-out');
          if (leave) leave.click();
          return until(function () { return all('.ca-ws-card.is-selected').length === 1; }, 3000, 'PickPanel trimmed Map selection');
        })
        .then(function () {
          check('PickPanel leave-out trims Map selection cleanly', all('.ca-ws-card.is-selected').length === 1 && !q('aside[aria-label="Selected sessions"]'));
          return key('Escape', 'Escape');
        })
        .then(function () {
          // Right inspector panel stays open after clearing selection and toggles via ListBar's hide/show button
          var toggle = q('.ca-boardbar-panel');
          check('inspector panel stays open after deselecting on Map', !!q('.ca-insp.ca-insp--empty') && !!toggle && toggle.getAttribute('aria-pressed') === 'true');
          if (!toggle) return wait(20);
          toggle.click();
          return until(function () { return !q('.ca-insp'); }, 2000, 'inspector panel hidden')
            .then(function () {
              check('hide button collapses the Board inspector panel', !q('.ca-insp') && toggle.getAttribute('aria-pressed') === 'false');
              toggle.click();
              return until(function () { return !!q('.ca-insp'); }, 2000, 'inspector panel restored');
            })
            .then(function () {
              check('show button restores the Board inspector panel', !!q('.ca-insp') && toggle.getAttribute('aria-pressed') === 'true');
            });
        })
        .then(function () {
          // Clicking a schedule hub opens SchedulePanel inside the Board page instead of leaving Map
          var hub = q('.ca-ws-hub');
          if (!hub) return wait(20);
          clickCard(hub);
          return until(function () { return !!q('.ca-schedinsp'); }, 3000, 'schedule panel inside Board')
            .then(function () {
              check('clicking a schedule hub opens SchedulePanel inside Board without leaving Map', !!q('.ca-ws') && !!q('.ca-schedinsp'));
              return key('Escape', 'Escape');
            });
        });
    })
    .then(function () {
      // Dragging empty space draws the selection marquee and box-selects cards
      var ws = q('.ca-ws');
      var r = ws.getBoundingClientRect();
      ws.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 2, clientX: r.left + 8, clientY: r.top + 8 }));
      ws.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, button: 0, pointerId: 2, clientX: r.right - 8, clientY: r.bottom - 8 }));
      return until(function () { return q('.ca-cv-marquee'); }, 2000, 'marquee on Map')
        .then(function () {
          var selectedDuring = all('.ca-ws-card.is-selected').length;
          ws.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 2, clientX: r.right - 8, clientY: r.bottom - 8 }));
          check('empty-space drag draws selection marquee and selects cards', selectedDuring >= 2, selectedDuring + ' hit');
          return key('Escape', 'Escape');
        });
    })
    .then(function () {
      // Spotlight toggles cleanly
      var spot = all('.ca-ws-pill').filter(function (b) { return /Action only/.test(b.textContent); })[0];
      check('Action only spotlight button exists', !!spot);
      spot.click();
      return wait(150).then(function () {
        check('Action only button reflects pressed state', spot.getAttribute('aria-pressed') === 'true');
        spot.click();
        return wait(150);
      });
    })
    .then(function () {
      // Clicking a cluster header opens the cluster overview drawer
      var head = q('.ca-ws-cluster-head');
      if (!head) return wait(50);
      var r = head.getBoundingClientRect();
      head.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: r.left + 10, clientY: r.top + 8 }));
      head.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1, clientX: r.left + 10, clientY: r.top + 8 }));
      return until(function () { return q('.ca-ws-panel'); }, 3000, 'cluster overview panel').then(function () {
        check('clicking cluster header opens Who’s doing what overview', all('.ca-ws-panel-row').length > 0, all('.ca-ws-panel-row').length + ' rows');
        return key('Escape', 'Escape');
      });
    })
    .then(function () {
      // Shelving removes the card from the board via board_op: remove
      var before = all('.ca-ws-card').length;
      var removesBefore = sent('board_op').filter(function (a) { return a.op.op === 'remove'; }).length;
      var shelve = q('.ca-ws-card .ca-cv-shelve');
      if (shelve) {
        shelve.click();
        return until(function () { return all('.ca-ws-card').length === before - 1; }, 3000, 'shelved card removed').then(function () {
          var removesAfter = sent('board_op').filter(function (a) { return a.op.op === 'remove'; }).length;
          check('shelving removes card from board via board_op', removesAfter === removesBefore + 1, 'removes: ' + removesBefore + ' -> ' + removesAfter);
        });
      }
      return wait(50);
    })
    .then(function () {
      // When multiple boards exist, switching to another board updates the Map cleanly and Back/Forward includes Boards
      var subs = subboards();
      if (subs.length < 2) return wait(50);
      var firstName = q('.ca-boardbar-name span').textContent;
      return wait(320).then(function () {
        subs[1].click();
        return until(function () { return q('.ca-boardbar-name span') && q('.ca-boardbar-name span').textContent !== firstName; }, 3000, 'second board shown')
          .then(function () {
            var secondName = q('.ca-boardbar-name span').textContent;
            check('switching to another board keeps Map view on the new board', !!q('.ca-ws') && secondName !== firstName, firstName + ' -> ' + secondName);
            return wait(320).then(function () {
              var back = all('.ca-histnav button')[0];
              var fwd = all('.ca-histnav button')[1];
              check('Back button enables after switching boards', !!back && back.getAttribute('aria-disabled') !== 'true', back ? back.title : 'missing');
              if (!back || back.getAttribute('aria-disabled') === 'true') return;
              back.click();
              return until(function () { return q('.ca-boardbar-name span') && q('.ca-boardbar-name span').textContent === firstName; }, 3000, 'Back returned to first board')
                .then(function () {
                  check('Back button returns to the previous board', q('.ca-boardbar-name span').textContent === firstName && !!q('.ca-ws'));
                  fwd.click();
                  return until(function () { return q('.ca-boardbar-name span') && q('.ca-boardbar-name span').textContent === secondName; }, 3000, 'Forward returned to second board');
                })
                .then(function () {
                  check('Forward button returns to the next board', q('.ca-boardbar-name span').textContent === secondName && !!q('.ca-ws'));
                });
            });
          });
      });
    })
    .then(function () {
      // Switching to Kanban lets standalone session cards multi-select into SessionPickPanel
      layoutBtn('Kanban').click();
      return until(function () { return q('.ca-kb-col'); }, 5000, 'board kanban view').then(function () {
        var sessRows = all('.ca-kb-cardrow').filter(function (row) {
          var f = row.querySelector('.ca-cv-card');
          return f && f.dataset.id && f.dataset.id.indexOf('session:') === 0;
        });
        if (sessRows.length < 2) return wait(50);
        sessRows[0].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
        return wait(50).then(function () {
          sessRows[1].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0, metaKey: true }));
          return until(function () { return q('aside[aria-label="Selected sessions"]'); }, 3000, 'SessionPickPanel on Kanban').then(function () {
            check('⌘-click multi-selects session cards on Kanban into SessionPickPanel', all('.ca-kb-cardrow.is-selected').length === 2);
          });
        });
      });
    })
    .then(function () {
      // Switching back to Canvas restores CanvasView and supports ⌘-click multi-select into SessionPickPanel
      layoutBtn('Canvas').click();
      return until(function () { return q('.ca-cv'); }, 5000, 'board canvas view')
        .then(function () { return wait(120); })
        .then(function () {
          var cv = q('.ca-cv');
          var cr = cv.getBoundingClientRect();
          var visibleSessions = function () {
            return all('.ca-cv-card.is-session').filter(function (el) {
              var r = el.getBoundingClientRect();
              return r.width > 20 && r.left >= cr.left + 4 && r.right <= cr.right - 4 && r.top >= cr.top + 4 && r.bottom <= cr.bottom - 72;
            });
          };
          var sessCards = visibleSessions();
          if (sessCards.length < 2) {
            check('switching back to Canvas restores CanvasView', !!q('.ca-cv') && !q('.ca-ws'));
            return;
          }
          var pickAt = function (el, opts) {
            var r = el.getBoundingClientRect();
            var init = Object.assign({ bubbles: true, button: 0, pointerId: 3, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 }, opts || {});
            cv.dispatchEvent(new PointerEvent('pointerdown', init));
            cv.dispatchEvent(new PointerEvent('pointerup', init));
          };
          pickAt(sessCards[0]);
          return wait(80)
            .then(function () {
              // Selecting card 0 opens the right panel, which narrows Canvas slightly, so re-read card 1's live rect.
              var second = visibleSessions().filter(function (el) { return el.dataset.id !== sessCards[0].dataset.id; })[0];
              if (!second) return;
              pickAt(second, { metaKey: true });
              return until(function () { return q('aside[aria-label="Selected sessions"]'); }, 3000, 'SessionPickPanel on Canvas');
            })
            .then(function () {
              check('Canvas shares ⌘-click multi-select into SessionPickPanel', all('.ca-cv-card.is-selected').length === 2 && !q('.ca-ws'));
            });
        });
    })
    .then(done)
    .catch(stopped);
})();
