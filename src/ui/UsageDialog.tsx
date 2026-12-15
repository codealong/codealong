// View › Analytics… (⇧⌘U), and a click on the usage bar: what sessions used and cost over the last
// days, from the token ledger (ledger.rs). It leads with what the work would have cost at API
// prices against what was paid (plans a day's share at a time, Claude's extra usage, accounts that
// pay by the token), then two charts over the same days, the running totals and each day's cost
// by account, and a table of it all by account, model, project, session or day. Prices and plans
// are config.toml's (`[prices]`, an account's `monthly` and `per_token`); the words for each
// number are spend.ts's.

import { useEffect, useMemo, useState } from 'react';
import { BEGAN, HANDS } from '../analytics';
import { experimentReport } from '../api';
import { agoPhrase } from '../format';
import { byProject, cacheShare, cumulative, dayLabel, leverage, money, readNote, SERIES, seriesColor, sessionLabel, stackOf, ticks, tokenCount, totalTokens } from '../spend';
import type { Board, DevicesView, ExperimentReport, Lane, Session, Spent, SpendDay, TokenReport } from '../types';
import { Button, cx, Dialog, Icon, Seg } from './primitives';
import { SessionsPart, type UsageView, VIEWS, YourPart } from './UsageAnalytics';
import { AXIS, bar, HitArea, PLOT, Tip, W, XAxis, xOf, YAxis } from './UsageChart';
import { ExperimentsPart } from './UsageExperiments';
import { useUsageReports } from './useUsageReports';

type By = 'account' | 'model' | 'project' | 'session' | 'day' | 'began' | 'turn';

const SPANS: { id: number; label: string }[] = [
  { id: 7, label: '7 days' },
  { id: 30, label: '30 days' },
  { id: 90, label: '90 days' },
  { id: 365, label: 'Year' },
];

const BYS: { id: By; label: string }[] = [
  { id: 'account', label: 'Account' },
  { id: 'model', label: 'Model' },
  { id: 'project', label: 'Project' },
  { id: 'session', label: 'Session' },
  { id: 'day', label: 'Day' },
];

/** With `[experimental] analytics` on: by how each session began, and by who began the turn each
 *  call was made in. */
const BYS_ANALYTICS: { id: By; label: string }[] = [...BYS, { id: 'began', label: 'Session started by' }, { id: 'turn', label: 'Turn started by' }];

interface Props {
  board: Board;
  devices: DevicesView | null;
  deviceLanes: Lane[];
  /** The account to show at first, from a click on its chip; null shows them all. */
  account: string | null;
  now: number;
  onClose: () => void;
  /** Shows a session on its own computer’s lane. */
  onShowSession: (key: string) => void;
  /** Settings › Accounts, where each account's plan price is set. */
  onAccounts: (account?: string) => void;
}

export function UsageDialog({ board, devices, deviceLanes, account: first, now, onClose, onShowSession, onAccounts }: Props) {
  const [days, setDays] = useState(30);
  const [account, setAccount] = useState<string | null>(first);
  const [by, setBy] = useState<By>('account');
  const [picked, setPicked] = useState('');
  // Your part / Sessions (`analytics`) and Experiments (`experiments`): each adds its tab(s).
  const analyticsOn = !!board.experimental?.analytics;
  const experimentsOn = !!board.experimental?.experiments;
  const views = useMemo<{ id: UsageView; label: string }[]>(() => {
    const out: { id: UsageView; label: string }[] = analyticsOn ? [...VIEWS] : [{ id: 'cost', label: 'Cost' }];
    if (experimentsOn) out.push({ id: 'experiments', label: 'Experiments' });
    return out;
  }, [analyticsOn, experimentsOn]);
  const [view, setView] = useState<UsageView>('cost');
  const reports = useUsageReports(board.usage, devices, picked, account, days, analyticsOn);
  const { machines, report, analytics, order, waiting } = reports;
  const [error, setError] = useState<string | null>(null);
  const [experiments, setExperiments] = useState<ExperimentReport | null>(null);
  const shown: UsageView = views.some((v) => v.id === view) ? view : 'cost';

  useEffect(() => {
    if (!experimentsOn) return;
    let live = true;
    const ask = () => experimentReport()
      .then((e) => { if (live) { setExperiments(e); setError(null); } })
      .catch((e: unknown) => live && setError(String(e)));
    void ask();
    const t = setInterval(ask, 30_000);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [experimentsOn]);

  const lanes = useMemo(() => [...board.lanes, ...deviceLanes], [board.lanes, deviceLanes]);
  const sessions = useMemo(() => new Map<string, Session>(lanes.flatMap((l) => l.sessions.map((s) => [s.key, s] as const))), [lanes]);
  const planAccount = account && machines[0].names.has(account) ? account : undefined;
  const loading = waiting.length > 0;
  const { problems, asOf } = coverage(reports, shown, error, picked, account, now);
  const empty = shown === 'experiments' ? !experiments : shown === 'cost' ? !report : !analytics;

  return (
    <Dialog
      className="ca-usage"
      title="Analytics"
      onClose={onClose}
      aside={<span className="ca-usage-asof">{asOf}</span>}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={() => onAccounts(planAccount)}>
            Plan prices…
          </Button>
          <Button variant="primary" size="sm" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-usage-body">
        <div className="ca-usage-filters">
          {views.length > 1 && <Seg options={views} value={shown} onPick={setView} label="View" />}
          {shown !== 'experiments' && <Seg options={SPANS} value={days} onPick={setDays} label="Days" look="text" />}
          {shown !== 'experiments' && <ReportFilters reports={reports} picked={picked} account={account} setPicked={setPicked} setAccount={setAccount} />}
        </div>
        {problems.length > 0 && <p className="ca-usage-coverage" role="status">{problems.join(' ')}</p>}
        {empty && problems.length > 0 && !loading ? null : shown === 'experiments' ? (
          !experiments ? (
            <p className="ca-empty">Reading experiment runs…</p>
          ) : (
            <div className="ca-usage-report">
              <ExperimentsPart report={experiments} sessions={sessions} now={now} onShowSession={onShowSession} />
            </div>
          )
        ) : shown !== 'cost' ? (
          !analytics ? (
            <p className="ca-empty">Reading what came in to your sessions…</p>
          ) : (
            <div className={cx('ca-usage-report', loading && 'is-loading')}>
              {shown === 'part' ? (
                <YourPart analytics={analytics} report={report} lanes={lanes} sessions={sessions} now={now} onShowSession={onShowSession} />
              ) : (
                <SessionsPart analytics={analytics} report={report} lanes={lanes} sessions={sessions} now={now} onShowSession={onShowSession} />
              )}
            </div>
          )
        ) : !report ? (
          <p className="ca-empty">Reading what your sessions used…</p>
        ) : (
          <div className={cx('ca-usage-report', loading && 'is-loading')}>
            <Stats report={report} onAccounts={() => onAccounts(planAccount)} />
            <Charts days={report.days} order={order} />
            <div className="ca-usage-by">
              <span className="ca-usage-by-label" id="ca-usage-by">
                By
              </span>
              <Seg options={analyticsOn ? BYS_ANALYTICS : BYS} value={by} onPick={setBy} labelledBy="ca-usage-by" look="text" />
            </div>
            <Table report={report} by={by} order={order} sessions={sessions} lanes={lanes} onAccount={(a) => setAccount(a)} onShowSession={onShowSession} />
            <Notes report={report} />
          </div>
        )}
      </div>
    </Dialog>
  );
}

type Reports = ReturnType<typeof useUsageReports>;

function coverage({ machines, order, report, waiting, missing, off }: Reports, shown: UsageView, error: string | null, picked: string, account: string | null, now: number) {
  if (shown === 'experiments') return { problems: error ? [error] : [], asOf: machines.length > 1 ? 'This computer' : '' };
  const problems = [...missing];
  if (picked && !machines.some((m) => m.id === picked)) problems.push('This computer is no longer linked.');
  else if (account && !order.includes(account)) problems.push('This account is no longer available.');
  if (off.length && shown !== 'cost') problems.push('Your part and Sessions are off on ' + off.join(', ') + '.');
  if (problems.length && report) problems.unshift('Partial totals.');
  const asOf = waiting.length && machines.length > 1 ? `Reading ${waiting.join(', ')}…`
    : report ? (readNote(report) ?? (report.asOf ? `Read ${agoPhrase(report.asOf, now)}` : 'Reading…')) : '';
  return { problems, asOf };
}

function ReportFilters({ reports, picked, account, setPicked, setAccount }: {
  reports: Reports;
  picked: string;
  account: string | null;
  setPicked: (id: string) => void;
  setAccount: (label: string | null) => void;
}) {
  const { machines, order } = reports;
  return (
    <>
      {(machines.length > 1 || picked) && (
        <div className="ca-start-select ca-usage-computer">
          <select aria-label="Computer" title={machines.find((m) => m.id === picked)?.name} value={picked} onChange={(e) => { setPicked(e.target.value); setAccount(null); }}>
            <option value="">All computers</option>
            {machines.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            {picked && !machines.some((m) => m.id === picked) && <option value={picked}>Unlinked computer</option>}
          </select>
          <Icon name="chevron-down" size={12} />
        </div>
      )}
      <div className="ca-start-select ca-usage-account">
        <select aria-label="Account" title={account ?? undefined} value={account ?? ''} onChange={(e) => setAccount(e.target.value || null)}>
          <option value="">All accounts</option>
          {account && !order.includes(account) && <option value={account}>{account}</option>}
          {order.map((a) => (
            <option key={a} value={a}>
              {a}
            </option>
          ))}
        </select>
        <Icon name="chevron-down" size={12} />
      </div>
    </>
  );
}

function Stats({ report: r, onAccounts }: { report: TokenReport; onAccounts: () => void }) {
  const plans = r.paying.reduce((s, p) => s + p.plan, 0);
  const extra = r.paying.reduce((s, p) => s + p.extra, 0);
  const byToken = r.paying.reduce((s, p) => s + p.tokens, 0);
  const priced = r.paying.some((p) => (p.monthly ?? 0) > 0 || p.perToken);
  const parts = [plans > 0 && `plans ${money(plans)}`, extra > 0 && `extra usage ${money(extra)}`, byToken > 0 && `by the token ${money(byToken)}`].filter(Boolean);
  const x = leverage(r.total.api, r.paid);
  const total = totalTokens(r.total.tokens);
  return (
    <div className="ca-usage-stats">
      <div className="ca-usage-stat">
        <span className="ca-usage-stat-label">At API prices</span>
        <span className="ca-usage-stat-value">{money(r.total.api)}</span>
        <span className="ca-usage-stat-note">what the work would have cost</span>
      </div>
      <div className="ca-usage-stat">
        <span className="ca-usage-stat-label">Paid</span>
        <span className="ca-usage-stat-value">{r.paid > 0 || priced ? money(r.paid) : '—'}</span>
        {parts.length > 0 ? (
          <span className="ca-usage-stat-note">{parts.join(' · ')}</span>
        ) : (
          <button type="button" className="ca-linkbtn ca-usage-stat-note" onClick={onAccounts}>
            Set what each plan costs
          </button>
        )}
      </div>
      <div className="ca-usage-stat">
        <span className="ca-usage-stat-label">Leverage</span>
        <span className="ca-usage-stat-value">{x ?? '—'}</span>
        <span className="ca-usage-stat-note">{x ? 'API prices for each dollar paid' : 'once something is paid'}</span>
      </div>
      <div className="ca-usage-stat">
        <span className="ca-usage-stat-label">Tokens</span>
        <span className="ca-usage-stat-value">{tokenCount(total)}</span>
        <span className="ca-usage-stat-note">{total > 0 ? `${Math.round(cacheShare(r.total.tokens) * 100)}% read from cache` : 'none yet'}</span>
      </div>
    </div>
  );
}

function Charts({ days, order }: { days: SpendDay[]; order: string[] }) {
  const [hover, setHover] = useState<{ i: number; chart: 'total' | 'daily' } | null>(null);
  const run = useMemo(() => cumulative(days), [days]);
  const accounts = useMemo(() => order.slice(0, SERIES).filter((a) => days.some((d) => (d.api[a] ?? 0) > 0)), [order, days]);
  const other = days.some((d) => Object.keys(d.api).some((a) => !accounts.includes(a) && d.api[a] > 0));
  return (
    <div className="ca-usage-charts" onMouseLeave={() => setHover(null)}>
      <figure className="ca-usage-chart">
        <figcaption className="ca-usage-legend">
          <span className="ca-usage-chart-title">Running total</span>
          <span className="ca-usage-key">
            <i className="ca-usage-linekey is-api" />
            At API prices
          </span>
          <span className="ca-usage-key">
            <i className="ca-usage-linekey is-paid" />
            Paid
          </span>
        </figcaption>
        <Running run={run} hover={hover?.i ?? null} tip={hover?.chart === 'total'} onHover={(i) => setHover(i === null ? null : { i, chart: 'total' })} />
      </figure>
      <figure className="ca-usage-chart">
        <figcaption className="ca-usage-legend">
          <span className="ca-usage-chart-title">Each day at API prices</span>
          {accounts.map((a) => (
            <span key={a} className="ca-usage-key">
              <i className="ca-usage-swatch" style={{ background: seriesColor(a, order) }} />
              {a}
            </span>
          ))}
          {other && (
            <span className="ca-usage-key">
              <i className="ca-usage-swatch" style={{ background: 'var(--line-strong)' }} />
              Other
            </span>
          )}
        </figcaption>
        <Daily days={days} order={order} hover={hover?.i ?? null} tip={hover?.chart === 'daily'} onHover={(i) => setHover(i === null ? null : { i, chart: 'daily' })} />
      </figure>
    </div>
  );
}

const RUN_H = 150;

function Running({ run, hover, tip, onHover }: { run: { day: string; api: number; paid: number }[]; hover: number | null; tip: boolean; onHover: (i: number | null) => void }) {
  const n = run.length;
  const top = 8;
  const base = RUN_H;
  const max = Math.max(1, ...run.map((r) => Math.max(r.api, r.paid)));
  const marks = ticks(max);
  const y = (v: number) => base - ((base - top) * v) / marks[marks.length - 1];
  const path = (pick: (r: { api: number; paid: number }) => number) => run.map((r, i) => `${i === 0 ? 'M' : 'L'}${xOf(i, n).toFixed(1)},${y(pick(r)).toFixed(1)}`).join(' ');
  const last = run[n - 1];
  const h = hover !== null ? run[hover] : null;
  return (
    <div className="ca-usage-plot">
      <svg viewBox={`0 0 ${W} ${RUN_H + AXIS}`} role="img" aria-label={last ? `Running total: ${money(last.api)} at API prices, ${money(last.paid)} paid` : 'Running total'}>
        <YAxis marks={marks} y={y} top={top} />
        {n > 0 && (
          <>
            <path d={`${path((r) => r.api)} L${xOf(n - 1, n).toFixed(1)},${base} L${xOf(0, n).toFixed(1)},${base} Z`} className="ca-usage-area" />
            <path d={path((r) => r.paid)} className="ca-usage-line is-paid" />
            <path d={path((r) => r.api)} className="ca-usage-line is-api" />
            <circle cx={xOf(n - 1, n)} cy={y(last.paid)} r={4} className="ca-usage-dot is-paid" />
            <circle cx={xOf(n - 1, n)} cy={y(last.api)} r={4} className="ca-usage-dot is-api" />
          </>
        )}
        {h && hover !== null && (
          <g className="ca-usage-cross">
            <line x1={xOf(hover, n)} x2={xOf(hover, n)} y1={top} y2={base} />
            <circle cx={xOf(hover, n)} cy={y(h.paid)} r={4} className="ca-usage-dot is-paid" />
            <circle cx={xOf(hover, n)} cy={y(h.api)} r={4} className="ca-usage-dot is-api" />
          </g>
        )}
        <XAxis days={run} y={RUN_H + AXIS - 6} />
        <HitArea n={n} top={top} height={base - top} onHover={onHover} />
      </svg>
      {tip && h && hover !== null && (
        <Tip x={xOf(hover, n)}>
          <span className="ca-usage-tip-day">By {dayLabel(h.day)}</span>
          <span className="ca-usage-tip-row">
            <i className="ca-usage-linekey is-api" />
            <b>{money(h.api)}</b> at API prices
          </span>
          <span className="ca-usage-tip-row">
            <i className="ca-usage-linekey is-paid" />
            <b>{money(h.paid)}</b> paid
          </span>
        </Tip>
      )}
    </div>
  );
}

const DAY_H = 110;

function Daily({ days, order, hover, tip, onHover }: { days: SpendDay[]; order: string[]; hover: number | null; tip: boolean; onHover: (i: number | null) => void }) {
  const n = days.length;
  const top = 8;
  const base = DAY_H;
  const stacks = days.map((d) => stackOf(d, order));
  const max = Math.max(1, ...stacks.map((s) => s.reduce((a, b) => a + b.api, 0)));
  const marks = ticks(max, 3);
  const scale = (base - top) / marks[marks.length - 1];
  const width = Math.min(24, (PLOT / Math.max(n, 1)) * 0.62);
  const h = hover !== null ? stacks[hover] : null;
  return (
    <div className="ca-usage-plot">
      <svg viewBox={`0 0 ${W} ${DAY_H + AXIS}`} role="img" aria-label="Each day's cost at API prices, by account">
        <YAxis marks={marks} y={(v) => base - v * scale} top={top} />
        {stacks.map((stack, i) => {
          let at = base;
          const x = xOf(i, n) - width / 2;
          return (
            <g key={days[i].day} className={cx('ca-usage-bar', hover === i && 'is-hover')}>
              {stack.map((s, k) => {
                const tall = s.api * scale;
                // Each segment above the first leaves a two-pixel gap below it.
                const gap = k > 0 ? Math.min(2, tall / 2) : 0;
                const y = at - tall;
                at = y;
                const height = Math.max(0, tall - gap);
                const topmost = k === stack.length - 1;
                const r = topmost ? Math.min(4, height / 2, width / 2) : 0;
                return <path key={s.account} d={bar(x, y, width, height, r)} fill={s.account === 'Other' ? 'var(--line-strong)' : seriesColor(s.account, order)} />;
              })}
            </g>
          );
        })}
        <XAxis days={days} y={DAY_H + AXIS - 6} />
        <HitArea n={n} top={top} height={base - top} onHover={onHover} />
      </svg>
      {tip && h && hover !== null && (
        <Tip x={xOf(hover, n)}>
          <span className="ca-usage-tip-day">{dayLabel(days[hover].day)}</span>
          {h.length === 0 && <span className="ca-usage-tip-row">Nothing used</span>}
          {[...h].reverse().map((s) => (
            <span key={s.account} className="ca-usage-tip-row">
              <i className="ca-usage-swatch" style={{ background: s.account === 'Other' ? 'var(--line-strong)' : seriesColor(s.account, order) }} />
              <b>{money(s.api)}</b> {s.account}
            </span>
          ))}
          {days[hover].paid > 0 && (
            <span className="ca-usage-tip-row">
              <i className="ca-usage-linekey is-paid" />
              <b>{money(days[hover].paid)}</b> paid
            </span>
          )}
        </Tip>
      )}
    </div>
  );
}

interface TableProps {
  report: TokenReport;
  by: By;
  order: string[];
  sessions: Map<string, Session>;
  lanes: Board['lanes'];
  onAccount: (account: string) => void;
  onShowSession: (key: string) => void;
}

interface Line {
  key: string;
  name: string;
  note?: string;
  swatch?: string;
  spent: Spent;
  act?: () => void;
  actTitle?: string;
}

function Table({ report: r, by, order, sessions, lanes, onAccount, onShowSession }: TableProps) {
  const lines: Line[] = useMemo(() => {
    switch (by) {
      case 'account':
        return r.accounts.map((s) => ({ key: s.key, name: s.key, swatch: seriesColor(s.key, order), spent: s, act: () => onAccount(s.key), actTitle: `Show ${s.key} alone` }));
      case 'model':
        return r.models.map((s) => ({ key: s.key, name: s.key || 'Unknown model', spent: s }));
      case 'project':
        return byProject(r.folders, lanes).map((s) => ({ key: s.key, name: s.key, spent: s }));
      case 'session':
        return r.sessions.map((s) => {
          const on = sessions.has(s.key);
          return { key: s.key, name: sessionLabel(s, sessions), note: [s.account, s.folder && s.folder.split('/').pop()].filter(Boolean).join(' · '), spent: s, act: on ? () => onShowSession(s.key) : undefined, actTitle: 'Show the session' };
        });
      case 'began':
      case 'turn': {
        const [rows, series] = by === 'began' ? [r.origins ?? [], BEGAN] : [r.hands ?? [], HANDS];
        return rows.map((s) => {
          const of = series.find((x) => x.id === s.key);
          return { key: s.key, name: of?.label ?? s.key, note: of?.about, swatch: of?.color, spent: s };
        });
      }
      case 'day':
        return [...r.days].reverse().map((d) => {
          const api = Object.values(d.api).reduce((a, b) => a + b, 0);
          const spent: Spent = { key: d.day, api, paid: d.paid, tokens: { input: 0, cacheRead: 0, cacheWrite: 0, output: 0, reasoning: 0 }, calls: 0, unpriced: 0, lastAt: 0 };
          return { key: d.day, name: dayLabel(d.day), spent: { ...spent, tokens: { ...spent.tokens, input: d.tokens } } };
        });
    }
  }, [r, by, order, sessions, lanes, onAccount, onShowSession]);
  const top = Math.max(1e-9, ...lines.map((l) => l.spent.api));
  if (lines.length === 0) return <p className="ca-empty">No session used anything in these days.</p>;
  return (
    <table className="ca-usage-table">
      <thead>
        <tr>
          <th scope="col">{BYS_ANALYTICS.find((b) => b.id === by)?.label}</th>
          <th scope="col" className="is-num">
            Tokens
          </th>
          <th scope="col" className="ca-usage-share-col" aria-label="Against the costliest" />
          <th scope="col" className="is-num">
            At API prices
          </th>
          <th scope="col" className="is-num">
            Paid
          </th>
        </tr>
      </thead>
      <tbody>
        {lines.map((l) => (
          <tr key={l.key}>
            <th scope="row">
              <span className="ca-usage-name">
                {l.swatch && <i className="ca-usage-swatch" style={{ background: l.swatch }} />}
                {l.act ? (
                  <button type="button" className="ca-linkbtn" title={l.actTitle} onClick={l.act}>
                    {l.name}
                  </button>
                ) : (
                  <span>{l.name}</span>
                )}
              </span>
              {l.note && <span className="ca-usage-note">{l.note}</span>}
            </th>
            <td className="is-num" title={tokensTitle(l.spent)}>
              {tokenCount(totalTokens(l.spent.tokens))}
            </td>
            <td className="ca-usage-share-col">
              {l.spent.api > 0 && <span className="ca-usage-share" style={{ width: `${(l.spent.api / top) * 100}%` }} />}
            </td>
            <td className="is-num" title={l.spent.unpriced > 0 ? `${tokenCount(l.spent.unpriced)} tokens of models with no price aren't counted` : undefined}>
              {money(l.spent.api)}
              {l.spent.unpriced > 0 && <span className="ca-usage-flag">+ unpriced</span>}
            </td>
            <td className="is-num">{l.spent.paid > 0 ? money(l.spent.paid) : <span className="ca-usage-none">—</span>}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function tokensTitle(s: Spent): string | undefined {
  const t = s.tokens;
  if (t.cacheRead + t.cacheWrite + t.output === 0) return undefined;
  return [`${tokenCount(t.input)} input`, `${tokenCount(t.cacheRead)} read from cache`, `${tokenCount(t.cacheWrite)} written to cache`, `${tokenCount(t.output)} output${t.reasoning ? `, ${tokenCount(t.reasoning)} of it thinking` : ''}`, `${s.calls.toLocaleString('en-US')} calls`].join('\n');
}

function Notes({ report: r }: { report: TokenReport }) {
  const extras = r.paying.filter((p) => p.extraNow);
  return (
    <div className="ca-usage-notes">
      {r.problem && (
        <p className="ca-usage-problem" role="alert">
          {r.problem}. These numbers leave it out until it reads.
        </p>
      )}
      {extras.map((p) => (
        <p key={p.account}>
          {p.account}’s extra usage this month: {money(p.extraNow![0])}
          {p.extraNow![1] != null ? ` of ${money(p.extraNow![1])}` : ''}, as Claude reports it.
        </p>
      ))}
      {r.unpriced.length > 0 && (
        <p>
          No price for {r.unpriced.join(', ')}: their tokens are counted and not priced. A price for one goes in config.toml as <code>[prices."{r.unpriced[0]}"]</code>, dollars per million tokens.
        </p>
      )}
      {r.untracked.length > 0 && (
        <p>
          {r.untracked.length === 1
            ? `${r.untracked[0]} keeps no record of tokens Codealong can read, so it isn’t here.`
            : `${r.untracked.join(', ')} keep no record of tokens Codealong can read, so they aren’t here.`}
        </p>
      )}
      <p>API prices are Anthropic’s, OpenAI’s and Google’s list prices per token. What a plan costs is counted a day’s share at a time.</p>
    </div>
  );
}
