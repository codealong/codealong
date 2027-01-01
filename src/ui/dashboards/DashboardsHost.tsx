// The main window's Dashboards view (`[experimental] dashboards`): the dashboard the sidebar picked,
// as its bar (its name, its keeper, when it was written, Refresh) over its sections in a grid,
// and the panel of an item picked beside it. It takes the board's and the panel's place in the
// window (App.tsx), so its panel is its own: a column of this view's, sized by its own handle.
// What it does with a dashboard is useDashboardsView.ts's, which the sidebar shares; what a
// dashboard holds is the engine's (dashboards/), and how it's shown dashboards/model.ts's.

import { useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { sendToBot } from '../../bots';
import { below, showContextMenu } from '../../contextMenu';
import { sectionMenu } from '../../dashboards/menus';
import { botMessage, copyTitle, isCopy, isStale, keeperShown, startPrompt, type KeeperShown } from '../../dashboards/model';
import type { DashboardsView } from '../../dashboards/useDashboardsView';
import { agoPhrase, count } from '../../format';
import { ALL_PROJECTS } from '../../quick';
import { errorText } from '../../report';
import type { Dashboard, DashItem, DashListed, DashSection } from '../../types';
import { BotChip } from '../BotFace';
import { ListBar } from '../ListBar';
import { Button, Chip, cx, Dialog, Icon } from '../primitives';
import { Resizer, usePanelWidth } from '../Resizer';
import { Reading } from '../Tip';
import { CustomBody, heardNow, MUTED_MS, pageVersion, type PageAsk } from './CustomSection';
import { ConfirmDialog, NameDialog } from './DashDialogs';
import { ItemPanel } from './ItemPanel';
import { LiveBody, liveOf, type LiveProps } from './LiveSection';
import { ShareDialog } from './ShareDialog';
import { FeedBody, ITEMS_SHOWN, ItemsBody, NoteBody, SectionCard, StatsBody } from './Sections';

const PANEL_WIDTH_KEY = 'codealong.dashboardPanelWidth';

export function DashboardsHost({ v }: { v: DashboardsView }) {
  const { dash, now } = v;
  const d = dash.dashboard;
  const [pick, setPick] = useState<{ dashboard: string; section: string; item: string } | null>(null);
  // An item picked on another dashboard isn't this one's, whatever its ids.
  const picked = pick && pick.dashboard === d?.id ? pick : null;
  const [all, setAll] = useState<ReadonlySet<string>>(new Set());
  const [panelWidth, setPanelWidth] = usePanelWidth(PANEL_WIDTH_KEY);
  // What a custom page asked, waiting on you; and when each page is heard again after a Cancel.
  const [pageAsk, setPageAsk] = useState<{ section: DashSection; ask: PageAsk } | null>(null);
  const muted = useRef<Record<string, number>>({});
  const listed = dash.listed.find((x) => x.id === dash.shownId) ?? null;
  const kept = keeperShown(d?.keeper ?? listed?.keeper, v.bots, v.schedules);
  const keeperBot = kept?.kind === 'bot' ? kept.bot : null;
  const shownItem = d && picked ? itemIn(d, picked.section, picked.item) : null;

  const ctx: SectionCtx = {
    d,
    now,
    picked,
    all,
    toggleAll: (id) => setAll((a) => toggled(a, id)),
    pick: (section, item) => setPick((was) => (d && !(was?.dashboard === d.id && was.section === section && was.item === item) ? { dashboard: d.id, section, item } : null)),
    menu: (s) =>
      void showContextMenu(
        sectionMenu(s, now, {
          restore: (x, version) => d && void v.apply({ op: 'restore', id: d.id, section: x.id, version }),
          remove: (x) => d && v.setAsking({ kind: 'remove', dashboard: d.id, s: x }),
        }),
      ).catch((e: unknown) => v.report.error(errorText(e))),
    showRef: v.showRef,
    ask: (section, ask) => {
      if (heardNow(!!pageAsk, muted.current[section.id] ?? 0, Date.now())) setPageAsk({ section, ask });
    },
    live: (board, since) => ({ board, since, project: d?.project ?? v.project, boards: v.boards, subjects: v.subjects, homes: v.homes, now, onShow: (r) => v.reveal({ kind: 'session', laneId: r.lane.id, key: r.session.key }), onOpen: v.openSession }),
  };

  return (
    <main className={cx('ca-board ca-dash-host', shownItem && 'has-panel')} aria-label="Dashboards" style={{ '--dash-panel-w': panelWidth ? `${panelWidth}px` : undefined } as CSSProperties}>
      <div className="ca-dash-col">
        {listed && <DashBar v={v} listed={listed} d={d} kept={kept} />}
        <Body v={v} listed={listed}>
          {d && d.sections.length > 0 && (
            <div className="ca-dash-grid">
              {d.sections.map((s) => (
                <SectionView key={s.id} s={s} ctx={ctx} />
              ))}
            </div>
          )}
        </Body>
      </div>
      {d && shownItem && (
        <>
          <Resizer panel="after" cssVar="--dash-panel-w" onResize={setPanelWidth} />
          <ItemPanel
            key={`${d.id}:${shownItem.s.id}:${shownItem.item.id}`}
            d={d}
            s={shownItem.s}
            item={shownItem.item}
            now={now}
            bot={keeperBot ? { name: keeperBot.name, slug: keeperBot.slug } : null}
            onClose={() => setPick(null)}
            onStart={() => v.start(startPrompt(d, shownItem.s, shownItem.item), d)}
            onAsk={(text) => {
              if (!keeperBot) return Promise.resolve();
              return sendToBot(keeperBot, botMessage(d, shownItem.s, shownItem.item, text)).then(
                () => v.report.info(`Sent to bot:${keeperBot.slug}.`),
                (e: unknown) => {
                  v.report.error(errorText(e));
                  throw e;
                },
              );
            }}
          />
        </>
      )}
      {v.asking && <Asked v={v} d={d} onClose={() => v.setAsking(null)} />}
      {pageAsk && d && (
        <PageAsked
          title={pageAsk.section.title}
          ask={pageAsk.ask}
          onDo={() => {
            const a = pageAsk.ask;
            if (a.ask === 'open') v.showRef(a.url);
            else if (a.ask === 'show') v.showRef(a.ref);
            else v.start(a.prompt, d);
            setPageAsk(null);
          }}
          onCancel={() => {
            muted.current[pageAsk.section.id] = Date.now() + MUTED_MS;
            setPageAsk(null);
          }}
        />
      )}
    </main>
  );
}

/** A dashboard's bar: its name, which drops the dashboards to show another (the way to one while
 *  the sidebar is folded, as a board's name is in BoardBar.tsx), its project when it's another's,
 *  its keeper (a click shows the bot's session or stand-in panel in Sessions, or the schedule in
 *  Schedules), when it was written, Refresh, and its menu. */
function DashBar({ v, listed, d, kept }: { v: DashboardsView; listed: DashListed; d: Dashboard | null; kept: KeeperShown | null }) {
  const stale = d ? d.sections.filter((s) => isStale(s, v.now)).length : 0;
  return (
    <ListBar>
      <div
        className="ca-dash-head"
        onContextMenu={(e) => {
          e.preventDefault();
          v.menu(listed);
        }}
      >
        <button type="button" className="ca-quiet ca-boardbar-name ca-dash-title" title="Show another dashboard, or make one" aria-haspopup="menu" onClick={(e) => v.menu(null, below(e.currentTarget))}>
          <span>{listed.name}</span>
          <Icon name="chevron-down" size={12} />
        </button>
        {isCopy(listed) && <Chip title={copyTitle(listed)}><span>Read only</span></Chip>}
        {listed.team?.kind === 'shared' && <SharedChip trouble={listed.team.trouble} onOpen={() => v.share(listed)} />}
        {listed.project !== v.project && (
          <span className="ca-chip">
            <span>{listed.project}</span>
          </span>
        )}
        {kept &&
          (kept.kind === 'bot' ? (
            <BotChip
              bot={kept.bot}
              face={kept.bot.face}
              title={kept.title}
              does={kept.bot.session ? 'show its session' : 'show it in Sessions'}
              onOpen={() => v.reveal({ kind: 'bot', id: kept.bot.id })}
            />
          ) : (
            <Chip title={kept.title} act={() => v.reveal({ kind: 'schedule', id: kept.schedule.id })} does="show it in Schedules">
              <Icon name="calendar" size={12} />
              <span>{kept.words}</span>
            </Chip>
          ))}
        <span className="ca-dash-headmeta">
          {`Updated ${agoPhrase(listed.updatedAt, v.now)}`}
          {stale > 0 ? ` · ${count(stale, 'section')} out of date` : ''}
        </span>
        {listed.keeper && (
          <Button variant="secondary" size="sm" icon="refresh" title={kept?.kind === 'bot' ? `Asks ${kept.words} to write it again` : 'Runs its schedule now'} onClick={() => v.refresh(listed)}>
            Refresh
          </Button>
        )}
        <Button variant="ghost" size="sm" icon="dots" aria-label={`${listed.name}'s menu`} title={isCopy(listed) ? 'Choose dashboard' : 'Rename, share, move, delete'} onClick={() => v.menu(listed)} />
      </div>
    </ListBar>
  );
}

/** Says a dashboard is shared with its project's team, and when the team's copy isn't as it is now;
 *  a click has who they are, and stops. */
function SharedChip({ trouble, onOpen }: { trouble?: string; onOpen: () => void }) {
  return (
    <Chip className={trouble && 'ca-dash-tone is-warn'} title={trouble ? `The team has it as it was: ${trouble.replace(/[.]$/, '')}` : 'Your team has a copy to read, which follows this one'} act={onOpen} does="see who, or stop">
      <Icon name="users" size={12} />
      <span>{trouble ? 'Shared, behind' : 'Shared'}</span>
    </Chip>
  );
}

/** What's under the bar: the dashboard's sections, or what there is instead. */
function Body({ v, listed, children }: { v: DashboardsView; listed: DashListed | null; children: ReactNode }) {
  const { dash } = v;
  if (!dash.read) return <Reading what="Reading dashboards…" place="board" className="ca-board-loading" />;
  if (!listed)
    return (
      <div className="ca-dash-empty">
        <h3>{v.project === ALL_PROJECTS ? 'No dashboards yet' : `No dashboards in ${v.project} yet`}</h3>
        <p>A dashboard is a page your agents, schedules and scripts keep up to date for you: headline numbers, what's coming up, what's open, what happened lately, and pages they draw themselves.</p>
        <p>
          Make one here, or ask an agent to: it makes one with <code className="ca-ic">codealong dashboard new</code> and writes it with <code className="ca-ic">codealong dashboard put</code>.
        </p>
        {dash.error && <p>{dash.error}</p>}
        <Button variant="primary" size="sm" icon="plus" onClick={() => v.setAsking({ kind: 'new' })}>
          New dashboard…
        </Button>
      </div>
    );
  const d = dash.dashboard;
  if (!d)
    return dash.error ? (
      <div className="ca-dash-empty">
        <p>{dash.error}</p>
      </div>
    ) : (
      <Reading what={`Reading ${listed.name}…`} place="board" className="ca-board-loading" />
    );
  if (d.sections.length === 0 && isCopy(d))
    return (
      <div className="ca-dash-empty">
        <h3>Nothing on it to read yet</h3>
        <p>What’s written on it shows here as it comes. Live sections and custom pages stay on the computer it’s from.</p>
      </div>
    );
  if (d.sections.length === 0)
    return (
      <div className="ca-dash-empty">
        <h3>Nothing on {d.name} yet</h3>
        <p>
          Its writers fill it in: an agent with <code className="ca-ic">codealong dashboard put {d.id} &lt;section&gt;</code>, a script a schedule runs, or a bot. <code className="ca-ic">codealong dashboard schema</code> says what each kind of section holds.
        </p>
      </div>
    );
  return <div className="ca-dash">{children}</div>;
}

/** The dialog the view asked for. */
function Asked({ v, d, onClose }: { v: DashboardsView; d: Dashboard | null; onClose: () => void }) {
  const a = v.asking;
  switch (a?.kind) {
    case 'new':
      return (
        <NameDialog
          title="New dashboard"
          lede={v.project === ALL_PROJECTS ? 'A page for your agents, schedules and scripts to keep up to date, in All projects.' : `A page in ${v.project} for your agents, schedules and scripts to keep up to date.`}
          name=""
          done="Make it"
          onClose={onClose}
          onSave={(name) =>
            // One you make here is pinned to the sidebar; one an agent makes with the command isn't.
            void v.dash.apply({ op: 'create', name, project: v.project, keeper: null, pinned: true }).then(
              (r) => r && v.side.onPick(r.id),
              (e: unknown) => v.report.error(errorText(e)),
            )
          }
        />
      );
    case 'rename':
      return <NameDialog title="Rename dashboard" lede={`${a.d.name}, in ${a.d.project}.`} name={a.d.name} done="Rename" onClose={onClose} onSave={(name) => void v.apply({ op: 'rename', id: a.d.id, name })} />;
    case 'delete':
      return <ConfirmDialog title={`Delete ${a.d.name}?`} lede={`Its ${count(a.d.sections, 'section')} and their earlier versions go with it, and its writers can't write to it any more.`} done="Delete" onClose={onClose} onDo={() => void v.apply({ op: 'delete', id: a.d.id }, `Deleted ${a.d.name}.`)} />;
    case 'share':
      return <ShareDialog d={a.d} onChanged={v.dash.again} onSaid={v.report.info} onClose={onClose} />;
    case 'remove':
      // The dashboard it was asked on, whichever shows when it's done.
      return <ConfirmDialog title={`Remove ${a.s.title}?`} lede={`It comes off ${d?.id === a.dashboard ? d.name : 'its dashboard'} with its earlier versions, until its writer writes it again.`} done="Remove" onClose={onClose} onDo={() => void v.apply({ op: 'remove', id: a.dashboard, section: a.s.id })} />;
    default:
      return null;
  }
}

/** What a custom page asked, put to you: done only once you press the window's own button. */
function PageAsked({ title, ask, onDo, onCancel }: { title: string; ask: PageAsk; onDo: () => void; onCancel: () => void }) {
  const what = ask.ask === 'open' ? { title: 'open a page in your browser', said: ask.url, done: 'Open' } : ask.ask === 'show' ? { title: 'show something in Codealong', said: ask.ref, done: 'Show' } : { title: 'start a session', said: ask.prompt, done: 'Put in the quick panel' };
  return (
    <Dialog
      className="ca-renamedlg"
      title={`${title} asks to ${what.title}`}
      lede="A custom section's page asked for this. It's done only if you say so."
      onClose={onCancel}
      onSubmit={onDo}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" autoFocus>
            {what.done}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <pre className="ca-dash-asked">{what.said.length > 600 ? `${what.said.slice(0, 600)}…` : what.said}</pre>
      </div>
    </Dialog>
  );
}

interface SectionCtx {
  d: Dashboard | null;
  now: number;
  picked: { section: string; item: string } | null;
  all: ReadonlySet<string>;
  toggleAll: (section: string) => void;
  pick: (section: string, item: string) => void;
  menu: (s: DashSection) => void;
  showRef: (ref: string) => void;
  ask: (section: DashSection, ask: PageAsk) => void;
  live: (board: string, since: string | null) => LiveProps;
}

/** A section as its kind draws it, in its card. */
function SectionView({ s, ctx }: { s: DashSection; ctx: SectionCtx }) {
  const { now } = ctx;
  const c = s.content;
  const shownAll = ctx.all.has(s.id);
  const more = (n: number) =>
    n > ITEMS_SHOWN ? (
      <button type="button" className="ca-linkbtn" onClick={() => ctx.toggleAll(s.id)}>
        {shownAll ? 'Show fewer' : `Show all ${n}`}
      </button>
    ) : null;
  const card = (body: ReactNode, extra: { count?: string; kind?: ReactNode; more?: ReactNode } = {}) => (
    <SectionCard s={s} now={now} onMenu={ctx.d && isCopy(ctx.d) ? undefined : () => ctx.menu(s)} count={extra.count} kind={extra.kind} more={extra.more}>
      {body}
    </SectionCard>
  );
  switch (c.kind) {
    case 'stats':
      return card(<StatsBody s={s} stats={c.stats} onLink={ctx.showRef} />);
    case 'items': {
      const flagged = c.items.filter((i) => i.flag).length;
      const picked = ctx.picked?.section === s.id ? ctx.picked.item : null;
      return card(<ItemsBody content={c} now={now} all={shownAll} picked={picked} onPick={(i: DashItem) => ctx.pick(s.id, i.id)} />, { count: `${c.items.length}${flagged ? ` · ${flagged} flagged` : ''}`, more: more(c.items.length) });
    }
    case 'feed':
      return card(<FeedBody entries={c.entries} now={now} all={shownAll} />, { more: more(c.entries.length) });
    case 'note':
      return card(<NoteBody text={c.text} />);
    case 'live': {
      const lp = ctx.live(c.board, c.since ?? null);
      const live = liveOf(lp);
      const kind = (
        <span className="ca-chip ca-dash-kind is-live" title="Codealong keeps it up to date from the board, as the work moves on">
          <Icon name="bolt" size={12} />
          <span>{`Live · ${live.doc?.name ?? c.board}${c.since ? `, ${c.since}` : ''}`}</span>
        </span>
      );
      return card(<LiveBody p={lp} live={live} />, { count: live.doc ? String(live.rows.length + live.more) : undefined, kind });
    }
    case 'custom': {
      const kind = (
        <span className="ca-chip ca-dash-kind" title="Drawn by its writer's own page, in a frame that can't reach the network or Codealong">
          <Icon name="code" size={12} />
          <span>Custom</span>
        </span>
      );
      return card(ctx.d && <CustomBody key={pageVersion(c.html)} dashboard={ctx.d.id} s={s} html={c.html} data={c.data} now={now} onAsk={(a) => ctx.ask(s, a)} />, { kind });
    }
  }
}

function itemIn(d: Dashboard, section: string, item: string): { s: DashSection; item: DashItem } | null {
  const s = d.sections.find((x) => x.id === section);
  if (s?.content.kind !== 'items') return null;
  const i = s.content.items.find((x) => x.id === item);
  return i ? { s, item: i } : null;
}

function toggled(set: ReadonlySet<string>, id: string): ReadonlySet<string> {
  const next = new Set(set);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}
