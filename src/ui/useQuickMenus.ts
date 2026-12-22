// Context menus and PR-link wiring for the quick panel (menus.ts, PrLink.tsx).

import type { PrTab } from '../agentReview';
import { hideQuick, showMain, todoOp } from '../api';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { useEditorIcons } from '../editors';
import { liveOrLatest } from '../lanes';
import * as menus from '../menus';
import { prRefOf } from '../prLinks';
import type { TodoRow } from '../quick';
import type { Row } from '../quickRows';
import { errorText, type Report } from '../report';
import { routeDone, todoLaneFor, toSessionSuggestion, type Suggestion } from '../route';
import { todoAgent, todoProjects } from '../todos';
import type { Board, DeviceView, Lane, PrItem, ProjectSummary, RouteChoice, RouteNote, Session } from '../types';
import { useDoneHelpers } from './DoneHelpers';
import { usePrLinks } from './PrLink';

export interface QuickMenusArgs {
  board: Board | null;
  allLanes: Lane[];
  deviceLanes: Lane[];
  devices?: readonly DeviceView[];
  projects: ProjectSummary[];
  setError: (error: string | null) => void;
  setInfo: (info: string | null) => void;
  openHere: (lane: Lane, target: string) => void;
  openSession: (lane: Lane, session: Session) => void;
  revealSession: (lane: Lane, session: Session, find?: string) => void;
  showSession: (lane: Lane, session: Session, find?: string) => void;
  answerSession: (lane: Lane, session: Session) => void;
  answerIn: (key: string, rename?: boolean) => void;
  inWaiting: (lane: Lane) => boolean;
  prepareTodo: (r: TodoRow) => void;
  revealTodo: (r: TodoRow) => void;
  openPr: (pr: PrItem) => void;
  openLink: (url: string) => void;
  revealPr: (pr: PrItem, tab?: PrTab | null) => void;
  startsTree: (sg: Suggestion & { kind: 'start' }) => boolean;
  start: (over?: { lane: Lane; newWorktree: boolean; agent?: string; only?: string[]; prompt?: string }, flip?: boolean) => void;
  send: (session: Session) => void;
  saveTodo: (where: Lane) => void;
  noteDone: (did: RouteChoice, via: RouteNote['via']) => void;
}

export function useQuickMenus(args: QuickMenusArgs) {
  const {
    board,
    allLanes,
    deviceLanes,
    devices,
    projects,
    setError,
    setInfo,
    openHere,
    openSession,
    revealSession,
    showSession,
    answerSession,
    answerIn,
    inWaiting,
    prepareTodo,
    revealTodo,
    openPr,
    openLink,
    revealPr,
    startsTree,
    start,
    send,
    saveTodo,
    noteDone,
  } = args;

  // For the menus: the editors' icons, and what's on the desktop.
  const icons = useEditorIcons(board?.apps);
  const onDesktop = menus.useDesktopPins();

  /** The session ⏎ opens for a todo, as in the main window: its primary one while that runs,
   *  else the live one, else the latest. */
  const todoSession = (r: TodoRow) => todoAgent(r.item);

  /** The latest session that worked on a PR, where it's listed. */
  const prSession = (pr: PrItem): { lane: Lane; session: Session } | null => {
    const found = pr.sessions.flatMap((x) => {
      const lane = board?.lanes.find((l) => l.id === x.lane);
      const session = lane?.sessions.find((s) => s.key === x.key);
      return lane && session ? [{ lane, session }] : [];
    });
    return liveOrLatest(found);
  };

  /** How the menus say how things went: under the input. */
  const menuReport: Report = { error: setError, info: setInfo };
  // Mark as done's question about helpers whose work isn't over (menus.ts `doneHelpers`).
  const askingHelpers = useDoneHelpers();

  /** What the panel can do to a session (menus.ts), for its menu. Reply here and Rename… go to
   *  the waiting window. */
  const quickCan = (lane: Lane, s: Session): menus.SessionCan =>
    ({
      doneHelpers: board ? { lanes: board.lanes, ask: askingHelpers.ask } : undefined,
      report: menuReport,
      open: openHere,
      terminal: board?.apps.terminal ?? 'Terminal',
      reveal: () => revealSession(lane, s),
      reply: () => answerSession(lane, s),
      rename: inWaiting(lane) ? () => answerIn(s.key, true) : undefined,
      labels: board?.labels,
      worktrees: board?.lanes,
      editors: board ? { apps: board.apps, icons } : undefined,
      desktop: onDesktop,
    }) satisfies menus.CanIn<'quick'>;
  const sessionMenuSpec = (lane: Lane, s: Session): MenuSpec => menus.sessionMenu(lane, s, quickCan(lane, s));

  /** A PR's menu, as every window has it. */
  const prMenuSpec = (pr: PrItem): MenuSpec => {
    const s = prSession(pr);
    return menus.prMenu(pr, {
      report: menuReport,
      open: () => openPr(pr),
      session: s ? { ...s, open: () => openSession(s.lane, s.session) } : undefined,
      reveal: () => revealPr(pr),
      desktop: onDesktop,
    });
  };

  /** A row's menu: a session's, PR's or todo's as every window has it, a suggestion's own. */
  const rowMenu = (r: Row) => {
    if (r.kind === 'more' || r.kind === 'sendto' || r.kind === 'skill') return;
    const show = (spec: MenuSpec) => void showContextMenu(spec).catch((e: unknown) => setError(errorText(e)));
    // What's typed going somewhere from a menu is noted as ⏎ on the row would note it.
    const noted = (did: RouteChoice, via: RouteNote['via'], run: () => void) => () => {
      noteDone(did, via);
      run();
    };
    if (r.kind === 'suggest') {
      const sg = r.s;
      if (sg.kind === 'send' || sg.kind === 'open') {
        show([...(sg.kind === 'send' ? [{ label: 'Send this prompt to it', run: noted(routeDone(sg, false), 'suggested', () => send(sg.session)) }, 'separator' as const] : []), ...sessionMenuSpec(sg.lane, sg.session)]);
      } else if (sg.kind !== 'look') {
        const tree = sg.kind === 'start' && startsTree(sg);
        // A todo links where one Jev suggests would: a start in a repo's free worktree is the repo's.
        const todoLane = sg.kind === 'start' ? todoLaneFor(sg.lane, allLanes) : sg.lane;
        show([
          { label: `Start a session in ${sg.lane.callsign}`, run: noted({ kind: 'start', target: sg.lane.id, newWorktree: tree }, 'suggested', () => start({ lane: sg.lane, newWorktree: sg.kind === 'start' && sg.newWorktree, agent: sg.kind === 'start' ? sg.agent : undefined, only: sg.kind === 'start' ? sg.needs?.accounts : undefined })) },
          { label: `Save as a todo in ${todoLane.project}`, run: noted({ kind: 'todo', target: todoLane.id }, 'suggested', () => saveTodo(todoLane)) },
        ]);
      }
      return;
    }
    if (r.kind === 'session') {
      // In Send to, what ⏎ does leads, as on a suggestion's menu.
      const sg = r.group === 'sendto' ? toSessionSuggestion(r.lane, r.session, r.p ?? 0) : null;
      show([...(sg?.kind === 'send' ? [{ label: 'Send this prompt to it', run: noted(routeDone(sg, false), 'send-to', () => send(sg.session)) }, 'separator' as const] : []), ...sessionMenuSpec(r.lane, r.session)]);
      return;
    }
    if (r.kind === 'pr' || r.kind === 'review') {
      show(prMenuSpec(r.pr));
      return;
    }
    const s = todoSession(r);
    show(
      menus.todoMenu(r.item.todo, {
        report: menuReport,
        start: () => prepareTodo(r),
        session: s ? { ...s, open: () => openSession(s.lane, s.session) } : undefined,
        reveal: () => revealTodo(r),
        // Straight to the engine, whose board shows it. Deleting is left to the main window,
        // which can put a todo back.
        edit: { run: (op) => void todoOp(op).catch((e: unknown) => menuReport.error(errorText(e))), todos: board?.todos, labels: board?.labels, projects: todoProjects(projects) },
        desktop: onDesktop,
      }),
    );
  };

  // PR links in the list's rows (PrLink.tsx): a PR, or a session on its card, shows in the main
  // window, as ⏎ on a row does.
  usePrLinks(
    board?.prs,
    board?.lanes,
    {
      report: menuReport,
      showPr: revealPr,
      showSession,
      showTodo: (todo) => {
        void hideQuick();
        void showMain({ kind: 'todo', id: todo.id });
      },
      showSchedule: (schedule) => {
        void hideQuick();
        void showMain({ kind: 'schedule', id: schedule.id });
      },
      showBot: (bot) => {
        void hideQuick();
        void showMain({ kind: 'bot', id: bot.id });
      },
      openSession,
      sessionMenu: (lane, s) => void showContextMenu(sessionMenuSpec(lane, s)).catch((e: unknown) => setError(errorText(e))),
      prMenu: (url, pr) => {
        const spec = pr ? prMenuSpec(pr) : menus.prMenu({ url, number: prRefOf(url)?.number ?? 0 }, { report: menuReport, open: () => openLink(url) });
        void showContextMenu(spec).catch((e: unknown) => setError(errorText(e)));
      },
      openLink,
    },
    board,
    deviceLanes,
    devices,
  );

  return { askingHelpers, todoSession, rowMenu };
}
