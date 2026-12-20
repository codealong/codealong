// What narrows a view's list, in its View menu (ListBar.tsx `ViewMenu`) where the sidebar once
// had it: the devices things run on, how recently they were active, their statuses, what else the
// view narrows by (`FacetChips`: agents, repos, labels, authors), and the views you saved. Whose
// rows a list shows (Sessions' people, PRs' authors) stays at the end of its bar (ListBar.tsx
// `Whose`). The chips beside the View button (`FilterChips`) say which filters are on, so a list
// never looks whole while it's narrowed.
// Devices, statuses and facets toggle, any number of each: none picked shows all.

import { useState, type CSSProperties, type ReactNode } from 'react';
import type { FacetId } from '../boardLists';
import type { DeviceFilter } from '../devices';
import { agoPhrase } from '../format';
import type { Filter } from '../lanes';
import type { SavedView } from '../savedViews';
import type { SideFacet } from '../sideLists';
import type { DevicesView, LabelColor, Status } from '../types';
import { cx, Icon, NavItem, PickChip, Seg, StatusGlyph } from './primitives';
import { LabelDot } from './TodoBits';

export interface SideAge {
  id: string;
  label: string;
  title: string;
}

export interface SideStatus {
  id: Filter;
  label: string;
  glyph?: Status;
  icon?: string;
  count: number;
  tone?: 'attn' | 'alert';
  title?: string;
}

export interface ViewFiltersProps {
  now: number;
  /** Linked devices; their filter shows only with at least one. */
  devices: DevicesView | null | undefined;
  /** The devices picked: `here` for this one, the others by short id. */
  deviceFilter: DeviceFilter;
  /** Picks a device, or unpicks it. */
  onDevice: (id: string) => void;
  onClearDevices: () => void;
  deviceNeeds: Map<string | null, number>;
  deviceWorking: Map<string | null, number>;
  ages: SideAge[];
  age: string;
  /** Todo and Canvas show everything, whatever its age. */
  ageApplies: boolean;
  onAge: (id: string) => void;
  statuses: SideStatus[];
  filter: readonly Filter[];
  /** Picks a status, or unpicks it. */
  onFilter: (f: Filter) => void;
  onClearFilters: () => void;
  /** What else narrows the view showing (boardLists.ts `facetsIn`): agents, repos, labels. */
  facets: SideFacet[];
  /** Picks one of a facet's options, or unpicks it. */
  onFacet: (id: FacetId, pick: string) => void;
  onClearFacet: (id: FacetId) => void;
  saved: SavedView[];
  /** The saved view the window shows, if it shows one. */
  savedOn: string | null;
  onApplySaved: (v: SavedView) => void;
  onSavedMenu: (v: SavedView) => void;
  /** A name for the view as it is, offered when you save it. */
  suggestion: string;
  onSave: (name: string) => void;
  /** This Mac's board hasn't been read yet: no counts show, since they'd be other devices' alone. */
  loading: boolean;
}

export function ViewFilters(p: ViewFiltersProps) {
  return (
    <div className="ca-viewfilters">
      <Devices {...p} />
      <div className="ca-label ca-viewfilters-head">Active in</div>
      <Seg
        className={cx('ca-viewfilters-ages', !p.ageApplies && 'is-off')}
        label="Active in"
        title={p.ageApplies ? undefined : 'This view shows everything, whatever its age'}
        options={p.ageApplies ? p.ages : p.ages.map((a) => ({ ...a, title: undefined }))}
        value={p.age}
        disabled={!p.ageApplies}
        onPick={p.onAge}
      />
      <FilterHead label="Status" onClear={p.filter.length > 0 ? p.onClearFilters : undefined} />
      <div className="ca-viewfilters-chips">
        {p.statuses.map((s) => (
          <PickChip key={s.id} on={p.filter.includes(s.id)} title={s.title} onPick={() => p.onFilter(s.id)}>
            {s.glyph ? <StatusGlyph status={s.glyph} size={9} title="" /> : s.icon ? <Icon name={s.icon} size={12} /> : null}
            <span>{s.label}</span>
            {!p.loading && <span className={cx('ca-side-chip-count', s.tone && s.count > 0 && `is-${s.tone}`)}>{s.count}</span>}
          </PickChip>
        ))}
      </div>
      {p.facets.map((f) => (
        <FacetChips key={f.id} facet={f} loading={p.loading} onPick={(pick) => p.onFacet(f.id, pick)} onClear={() => p.onClearFacet(f.id)} />
      ))}
      <Saved {...p} />
    </div>
  );
}

/** The devices, each with what needs you there and what's working, to narrow the view to. */
function Devices(p: ViewFiltersProps) {
  if (!p.devices?.enabled || p.devices.devices.length === 0) return null;
  const { me, devices, phones } = p.devices;
  return (
    <>
      <FilterHead label="Devices" onClear={p.deviceFilter.length > 0 ? p.onClearDevices : undefined} />
      <DeviceRow
        lead={<Icon name="device-desktop" size={14} />}
        name={me.name || 'This device'}
        sub={p.loading ? 'This machine · reading sessions…' : `This machine · ${p.deviceWorking.get(null) ?? 0} working`}
        needs={p.deviceNeeds.get(null) ?? 0}
        active={p.deviceFilter.includes('here')}
        onClick={() => p.onDevice('here')}
      />
      {devices.map((d) => (
        <DeviceRow
          key={d.key}
          lead={<i className={`ca-labeldot ca-viewfilters-devdot is-${d.color}`} aria-hidden="true" />}
          name={d.name}
          sub={d.online ? `${p.deviceWorking.get(d.short) ?? 0} working` : d.lastSeen ? `Away · seen ${agoPhrase(d.lastSeen, p.now)}` : 'Away'}
          title={d.online ? `Connected ${d.via === 'iroh' ? 'through iroh' : 'on your tailnet'}` : undefined}
          away={!d.online}
          needs={p.deviceNeeds.get(d.short) ?? 0}
          active={p.deviceFilter.includes(d.short)}
          onClick={() => p.onDevice(d.short)}
        />
      ))}
      {phones.map((d) => (
        <DeviceRow
          key={d.key}
          lead={<Icon name="device-mobile" size={14} />}
          name={d.name}
          sub={d.online ? 'Watches' : d.lastSeen ? `Watches · seen ${agoPhrase(d.lastSeen, p.now)}` : 'Watches'}
          title="Phones and tablets watch; they run no sessions of their own"
          away={!d.online}
        />
      ))}
    </>
  );
}

/** The views you saved, and Save this view while the window shows none of them. */
function Saved(p: ViewFiltersProps) {
  const [naming, setNaming] = useState<string | null>(null);
  const save = () => {
    if (naming === null) return;
    p.onSave(naming.trim() || p.suggestion);
    setNaming(null);
  };
  return (
    <>
      <div className="ca-label ca-viewfilters-head">Saved views</div>
      {p.saved.map((v) => (
        <NavItem key={v.id} icon="star" label={v.name} active={p.savedOn === v.id} title="Right-click to update or delete it" onClick={() => p.onApplySaved(v)} onContextMenu={() => p.onSavedMenu(v)} />
      ))}
      {naming !== null ? (
        <input
          className="ca-viewfilters-name"
          autoFocus
          value={naming}
          placeholder={p.suggestion}
          aria-label="Name this view"
          spellCheck={false}
          onChange={(e) => setNaming(e.target.value)}
          onBlur={() => setNaming(null)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              save();
            } else if (e.key === 'Escape') {
              // Escape puts the name away, not the View menu around it.
              e.preventDefault();
              e.stopPropagation();
              setNaming(null);
            }
          }}
        />
      ) : (
        p.savedOn === null && (
          <button type="button" className="ca-nav ca-viewfilters-save" onClick={() => setNaming(p.suggestion)}>
            <Icon name="plus" size={14} />
            <span className="ca-nav-label">Save this view</span>
          </button>
        )
      )}
    </>
  );
}

/** How many of a facet's options show before "more": the rest are a click away. */
const FACET_SHOWN = 8;

/** A facet's options as the statuses are, toggles with counts, each with what marks it: a repo's
 *  book, a label's dot in its color, an author's head. A long list shows its first few, the picked ones always. */
function FacetChips({ facet: f, loading, onPick, onClear }: { facet: SideFacet; loading: boolean; onPick: (pick: string) => void; onClear: () => void }) {
  const [all, setAll] = useState(false);
  if (f.options.length === 0) return null;
  const shown = all ? f.options : f.options.filter((o, i) => i < FACET_SHOWN || f.picked.includes(o.id));
  const more = f.options.length - shown.length;
  return (
    <>
      <FilterHead label={f.label} onClear={f.picked.length > 0 ? onClear : undefined} />
      <div className="ca-viewfilters-chips">
        {shown.map((o) => {
          const on = f.picked.includes(o.id);
          return (
            <PickChip key={o.id} on={on} title={o.title} onPick={() => onPick(o.id)}>
              {f.id === 'repos' && <Icon name="book" size={12} />}
              {f.id === 'authors' && <Icon name="user" size={12} />}
              {f.id === 'prLabels' && <i className="ca-labeldot ca-prlabel-dot" style={o.color ? ({ '--prlabel': `#${o.color}` } as CSSProperties) : undefined} aria-hidden="true" />}
              {(f.id === 'labels' || f.id === 'sessionLabels') && <LabelDot label={{ id: o.id, name: o.label, color: (o.color ?? 'gray') as LabelColor }} />}
              <span>{o.label}</span>
              {!loading && <span className="ca-side-chip-count">{o.count}</span>}
            </PickChip>
          );
        })}
        {(more > 0 || all) && (
          <button type="button" className="ca-linkbtn ca-viewfilters-more" onClick={() => setAll(!all)}>
            {all ? 'Fewer' : `${more} more`}
          </button>
        )}
      </div>
    </>
  );
}

/** A section's heading, with a way to unpick everything picked in it. */
export function FilterHead({ label, onClear }: { label: string; onClear?: () => void }) {
  return (
    <div className="ca-label ca-viewfilters-head is-row">
      <span>{label}</span>
      {onClear && (
        <button type="button" className="ca-viewfilters-clear" onClick={onClear}>
          Clear
        </button>
      )}
    </div>
  );
}

function DeviceRow({ lead, name, sub, title, needs, away, active, onClick }: { lead: ReactNode; name: string; sub: string; title?: string; needs?: number; away?: boolean; active?: boolean; onClick?: () => void }) {
  const body = (
    <>
      {lead}
      <span className="ca-viewfilters-dev">
        <span className="ca-viewfilters-devname">{name}</span>
        <span className="ca-viewfilters-devsub">{sub}</span>
      </span>
      {needs ? <span className="ca-nav-badge">{needs}</span> : null}
    </>
  );
  if (!onClick) {
    return (
      <div className={cx('ca-nav ca-viewfilters-devrow is-static', away && 'is-away')} title={title}>
        {body}
      </div>
    );
  }
  return (
    <button type="button" className={cx('ca-nav ca-viewfilters-devrow', active && 'is-active', away && 'is-away')} aria-pressed={active} title={title} onClick={onClick}>
      {body}
    </button>
  );
}
