// List rows, panel back-links, bay/section headers, reorder hints, and sidebar navigation items.

import type { CSSProperties, MouseEvent as ReactMouseEvent, ReactNode } from 'react';
import { fieldAt, typingIn } from '../../contextMenu';
import { contextPress } from '../../platform';
import type { Bay, Status } from '../../types';
import type { DragProps } from '../useRowDrag';
import { BAY_WORD, cx, Icon, Kbd, StatusGlyph } from './glyphs';

/** Whether a press on a list's row selects it: the primary button, without ⌃, which macOS takes
 *  as a right-click. A right-click opens the row's menu and leaves the selection where it was. */
export function selects(e: { button: number; ctrlKey: boolean }): boolean {
  return e.button === 0 && !contextPress(e);
}

/** A row's answer to a right-click: its own menu in place of the webview's, and in place of
 *  the menu of a row it's on (an agent's line on its worktree's row). */
export function rowMenu(show: (() => void) | undefined): ((e: Pick<ReactMouseEvent, 'preventDefault' | 'stopPropagation'>) => void) | undefined {
  if (!show) return undefined;
  return (e) => {
    e.preventDefault();
    e.stopPropagation();
    show();
  };
}

/** A panel header's answer to a right-click anywhere on it: the menu of what the panel shows, as
 *  its row has it in the list. Anything inside with a menu of its own keeps it (it prevents the
 *  default), as does a text field you're typing in. One you weren't typing in, such as a todo's
 *  title, is part of the header, and lets go of any keyboard the right-click gave it, so the next
 *  key doesn't type over a word it selected. */
export function headerMenu(show: (() => void) | undefined): ((e: Pick<ReactMouseEvent, 'defaultPrevented' | 'preventDefault' | 'target'>) => void) | undefined {
  if (!show) return undefined;
  return (e) => {
    if (e.defaultPrevented || typingIn(e.target)) return;
    e.preventDefault();
    const field = fieldAt(e.target);
    if (field && document.activeElement === field) field.blur();
    show();
  };
}

interface RowProps {
  id?: string;
  /** An `option` (the default) is a row the list selects. A `heading` heads the rows after it (a
   *  repo's sessions, in Sessions grouped by repo) at `level`: it isn't selected itself. */
  role?: 'option' | 'heading';
  level?: number;
  label?: string;
  selected?: boolean;
  className?: string;
  /** What its stylesheet reads of it: how far in it's nested (LaneRow.tsx `treeStyle`). */
  style?: CSSProperties;
  /** Dragging it (`useRowDrag`'s `rowProps`): where it starts, its place among the ordered rows,
   *  the marks of a drag under way, and with them the grip at its start. */
  drag?: DragProps;
  /** A press with the main button selects it; the event says which keys were held. */
  onSelect?: (e: ReactMouseEvent) => void;
  /** A click on the row (e.g. collapsing a non-selectable group header). */
  onClick?: (e: ReactMouseEvent) => void;
  /** A double-click opens it. */
  onOpen?: (e: ReactMouseEvent) => void;
  /** A right-click (or ⌃-click) opens its menu and doesn't select it: the menu is for the row
   *  under the pointer, which contextMenu.ts rings while the menu is up. */
  onMenu?: () => void;
  children?: ReactNode;
}

/** A list's row: every list's rows are this, so a press, a double-click, a right-click and a
 *  drag mean the same in each. What's in the row, and its classes, are the list's own. */
export function Row({ id, role = 'option', level, label, selected = false, className, style, drag, onSelect, onClick, onOpen, onMenu, children }: RowProps) {
  return (
    <div
      id={id}
      role={role}
      aria-level={level}
      aria-label={label}
      aria-selected={role === 'option' ? selected : undefined}
      className={cx(className, selected && 'is-selected', drag?.extraClass)}
      style={style}
      data-drag-of={drag?.dragOf}
      data-pin-index={drag?.pinIndex}
      onPointerDown={drag?.onPointerDown}
      onMouseDown={onSelect && ((e) => selects(e) && onSelect(e))}
      onClick={onClick}
      onDoubleClick={onOpen}
      onContextMenu={rowMenu(onMenu)}
    >
      {drag && (
        <span className="ca-grip" aria-hidden="true">
          <Icon name="grip-vertical" size={10} />
        </span>
      )}
      {children}
    </div>
  );
}

/** Where a panel shown in place of another goes back to, and its name. */
export interface PanelBackTo {
  label: string;
  onBack: () => void;
  title?: string;
}

/** The way back to the panel this one shows in place of: a session shown under a schedule, a PR
 *  from a session's, worktree's or todo's chip, a worktree from any of them. At the start of the
 *  strip over it where it has one (`strip`, SessionPanel.tsx `QueueStrip`), else over its header. */
export function PanelBack({ back, strip = false }: { back: PanelBackTo; strip?: boolean }) {
  return (
    <button type="button" className={cx('ca-linkbtn', 'ca-panelback', strip && 'is-strip')} title={back.title ?? `Back to ${back.label}`} onClick={back.onBack}>
      <Icon name="chevron-left" size={12} />
      <span>{back.label}</span>
    </button>
  );
}

function BayLead({ folded, onToggle, children }: { folded?: boolean; onToggle?: () => void; children: ReactNode }) {
  if (!onToggle) return <>{children}</>;
  return (
    <button type="button" className="ca-bay-toggle" aria-expanded={!folded} onClick={onToggle}>
      <Icon name={folded ? 'chevron-right' : 'chevron-down'} size={12} className="ca-bay-chevron" />
      {children}
    </button>
  );
}

export function BayHeader({ bay, count, action, folded, onToggle }: { bay: Bay; count: number; action?: ReactNode; folded?: boolean; onToggle?: () => void }) {
  const glyph: Partial<Record<Bay, Status>> = { needs: 'needs', working: 'working', unread: 'unread', idle: 'idle' };
  const g = glyph[bay];
  return (
    <div className={cx('ca-bay', `ca-bay--${bay}`, folded && 'is-folded')} role="heading" aria-level={3}>
      <BayLead folded={folded} onToggle={onToggle}>
        {g ? <StatusGlyph status={g} size={10} title="" /> : <Icon name={bay === 'merged' ? 'merge' : 'pr'} size={12} />}
        <span>{BAY_WORD[bay]}</span>
        <span className="ca-bay-count">{count}</span>
      </BayLead>
      {action && <span className="ca-bay-action">{action}</span>}
    </div>
  );
}

/** A section that isn't a bay: Pinned, the days in Sessions, Archived. A `chip` goes right after
 *  its count (Pinned's snoozed pins): a click on the heading's room past it folds it all the same. */
export function SectionHeader({ icon, label, count, chip, hint, folded, onToggle }: { icon?: string; label: string; count: number; chip?: ReactNode; hint?: ReactNode; folded?: boolean; onToggle?: () => void }) {
  return (
    <div className={cx('ca-bay ca-bay--section', folded && 'is-folded', !!chip && 'has-chip')} role="heading" aria-level={3} onClick={!!chip && onToggle ? (e) => e.target === e.currentTarget && onToggle() : undefined}>
      <BayLead folded={folded} onToggle={onToggle}>
        {icon && <Icon name={icon} size={12} />}
        <span>{label}</span>
        <span className="ca-bay-count">{count}</span>
      </BayLead>
      {chip && <span className="ca-bay-chip">{chip}</span>}
      {hint && <span className="ca-bay-action ca-bay-hint">{hint}</span>}
    </div>
  );
}

/** A section header's hint for rows in your order (Pinned, a todo section): each chord on one
 *  cap, as the hotkey strip says its keys. With `hover`, it stays hidden until the section's
 *  header is hovered or focused (rows.css). */
export function ReorderHint({ hover = false }: { hover?: boolean }) {
  return (
    <span className={cx('ca-keyhint', hover && 'is-hover-hint')}>
      Drag or <Kbd keys={['⌃⌘↑']} /> <Kbd keys={['⌃⌘↓']} /> to reorder
    </span>
  );
}

interface NavItemProps {
  label: string;
  /** Said beside the label, quieter: a board's project under All projects. */
  note?: string;
  icon?: string;
  glyph?: Status;
  count?: number;
  active?: boolean;
  child?: boolean;
  tone?: 'attn' | 'alert';
  /** Drawn where the glyph or icon goes, for a mark of its own (a device's color). */
  lead?: ReactNode;
  /** A count that asks for you, in a solid badge before the plain count. */
  badge?: number;
  badgeTitle?: string;
  /** The keys that go to it, shown in the count's place while the pointer is on it. */
  kbd?: string[];
  className?: string;
  title?: string;
  onClick?: () => void;
  onContextMenu?: () => void;
}

export function NavItem({ label, note, icon, glyph, count, active, child, tone, lead, badge, badgeTitle, kbd, className, title, onClick, onContextMenu }: NavItemProps) {
  return (
    <button
      type="button"
      className={cx('ca-nav', active && 'is-active', child && 'is-child', kbd && 'has-kbd', className)}
      aria-pressed={active}
      title={title}
      onClick={onClick}
      onContextMenu={
        onContextMenu &&
        ((e) => {
          e.preventDefault();
          onContextMenu();
        })
      }
    >
      {lead ?? (glyph ? <StatusGlyph status={glyph} size={10} title="" /> : icon ? <Icon name={icon} size={14} /> : null)}
      <span className="ca-nav-label">{label}</span>
      {note && <span className="ca-nav-note">{note}</span>}
      {badge ? (
        <span className="ca-nav-badge" title={badgeTitle}>
          {badge}
        </span>
      ) : null}
      {count != null && <span className={cx('ca-nav-count', tone && count > 0 && `is-${tone}`)}>{count}</span>}
      {kbd && <Kbd keys={kbd} />}
    </button>
  );
}
