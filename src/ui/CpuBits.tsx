// What uses the CPU (cpu.ts), on the heartbeat's card (Pulse.tsx) and a machine's (MachineChip.tsx),
// and one session's part of it: in the line of its panel's header, with what it runs on a card, and
// on its row when it's a lot.

import { Fragment } from 'react';
import { showMain } from '../api';
import { coresFigure, coresWords, cpuRows, programName, ROW_SAYS, useCpuUse, useSessionCores, useSessionCpu } from '../cpu';
import type { CpuUse } from '../types';
import { HoverCard, useHoverCard } from './HoverCard';
import { cx, SessionEmblem } from './primitives';

function Heading({ children, cpus }: { children: string; cpus: number }) {
  return (
    <div className="ca-pulse-heading">
      {children}
      <span className="ca-hovercard-meta">Cores of {cpus}, last minute</span>
    </div>
  );
}

/** A bar as long as its part of the row that uses the most. */
function Used({ cores, most, quiet }: { cores: number; most: number; quiet?: boolean }) {
  return (
    <>
      <span className={cx('ca-meter-track', quiet && 'is-quiet')} aria-hidden="true">
        <span className="ca-meter-fill" style={{ width: `${most > 0 ? (100 * cores) / most : 0}%` }} />
      </span>
      <span className={cx('ca-cpu-cores', quiet && 'is-quiet')}>{coresFigure(cores)}</span>
    </>
  );
}

/** What uses this machine's CPU: the sessions that use the most, each shown on a click, then the
 *  rest. Nothing until the server has looked twice. */
export function CpuUsers({ onShow }: { onShow: () => void }) {
  const use = useCpuUse();
  return use && <CpuRows use={use} onShow={onShow} />;
}

function CpuRows({ use, onShow }: { use: CpuUse; onShow: () => void }) {
  const { sessions, rest } = cpuRows(use);
  const most = Math.max(...[...sessions, ...rest].map((r) => r.cores));
  return (
    <div className="ca-cpu ca-hovercard-sec">
      <Heading cpus={use.cpus}>Using the CPU</Heading>
      {sessions.map((s) => (
        <Fragment key={s.key}>
          <button
            type="button"
            className="ca-cpu-session"
            title={`${s.title}\nClick to show it`}
            onClick={() => {
              onShow();
              // The main window is told what to show as another window would tell it.
              void showMain({ kind: 'session', laneId: '', key: s.key });
            }}
          >
            <SessionEmblem emblem={s.emblem} of={s.key} size={14} />
            <span>{s.title}</span>
          </button>
          <Used cores={s.cores} most={most} />
        </Fragment>
      ))}
      {sessions.length > 0 && <hr />}
      {rest.map((r) => (
        <Fragment key={r.name}>
          <span className="ca-cpu-name is-quiet">{r.name}</span>
          <Used cores={r.cores} most={most} quiet />
        </Fragment>
      ))}
    </div>
  );
}

/** How much of the CPU a session uses, in its header's line of where it stands, with what it runs
 *  on a card. Nothing for one that uses next to none, or on another machine. */
export function SessionCpuWords({ sessionKey }: { sessionKey: string }) {
  const card = useHoverCard();
  const s = useSessionCpu(sessionKey);
  const cpus = useCpuUse()?.cpus ?? 0;
  if (!s) return null;
  return (
    <>
      <span aria-hidden="true">·</span>
      <span
        ref={(el) => void (card.anchor.current = el)}
        className="ca-sessinsp-cpu"
        tabIndex={0}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
        onFocus={(e) => e.currentTarget.matches(':focus-visible') && card.show()}
        onBlur={card.hide}
      >
        {coresWords(s.cores)}
      </span>
      {card.open && (
        <HoverCard card={card} label="What it uses of the CPU" className="ca-cpucard">
          <div className="ca-cpu">
            <Heading cpus={cpus}>CPU</Heading>
            {s.programs.map((p) => (
              <Fragment key={p.name ?? ''}>
                <span className="ca-cpu-name" title={p.name ? undefined : 'Commands that ended between two readings, ten seconds apart'}>{programName(p)}</span>
                <Used cores={p.cores} most={s.programs[0].cores} />
              </Fragment>
            ))}
          </div>
        </HoverCard>
      )}
    </>
  );
}

const ROW_TITLE = 'What it and everything it runs use of the CPU, over the last minute';

/** The same on its row, once it's a lot, in `className`'s look: a one-line row's words (RowEnd.tsx)
 *  or a two-line one's chips (LaneRow.tsx). */
export function RowCpu({ sessionKey, className }: { sessionKey: string; className: string }) {
  const cores = useSessionCores(sessionKey);
  return cores >= ROW_SAYS ? <span className={className} title={ROW_TITLE}>{coresWords(cores)}</span> : null;
}

/** The last column of a list sorted by it: every session's that uses any. */
export function CpuColumn({ sessionKey }: { sessionKey: string }) {
  const cores = useSessionCores(sessionKey);
  return cores > 0 ? <span title={`${coresWords(cores)}. ${ROW_TITLE}, which sets its place in the list.`}>{coresFigure(cores)}</span> : null;
}
