// The board and wire types as the Rust engine serializes them (`src/wire/types.ts`, generated
// directly from Rust via `ts-rs` in `src-tauri/src/wiretypes.rs`). Option<T> arrives as null.
//
// Everything imports from './types'. Most types are re-exported verbatim from `./wire/types`;
// below are only:
// - `Target`'s frontend-only `image` icon URL and `BarGroup` narrowed to active bar groups,
// - `TranscriptPage` specialized to `TranscriptItem`,
// - legacy aliases whose Rust struct has a module-prefixed name, and
// - a handful of UI-only types and runtime constants.

import type * as Wire from './wire/types';

export type * from './wire/types';

/** An open target with an optional editor icon data URL populated by `src/editors.ts`. */
export type Target = Wire.Target & {
  image?: string;
};

export type BarGroup = 'needs' | 'unread' | 'working';
export type BarItem = Omit<Wire.BarItem, 'group'> & { group: BarGroup };
export type BarFeed = Omit<Wire.BarFeed, 'items'> & { items: BarItem[] };

export type TranscriptPage = Wire.TranscriptPage<Wire.TranscriptItem>;

// ── Aliases for Rust wire types whose generated names carry a module prefix ─────────────────
export type TokenCounts = Wire.LedgerTokens;
export type SpendDay = Wire.TokenDay;
export type AccountPaid = Wire.TokenPaid;
export type Count = Wire.AnalyticsCount;
export type PartDay = Wire.AnalyticsPartDay;
export type PartMarks = Wire.AnalyticsMarks;
export type PartRow = Wire.AnalyticsPartRow;
export type PartPrompt = Wire.AnalyticsPrompt;
export type Part = Wire.AnalyticsPart;
export type LeftSession = Wire.AnalyticsLeft;
export type HangingSession = Wire.AnalyticsHanging;
export type Outcomes = Wire.AnalyticsOutcomes;

export type DevBehind = Wire.UpdateBehind;
export type PointerScroller = Wire.PageScroller;

export type IdleSession = Wire.Idle;
export type KeptSession = Wire.IdleKept;
export type StaleTab = Wire.Stale;

export type TextHit = Wire.Hit;
export type TextFound = Wire.Found;
export type HostedStream = Wire.Stream;

export type DeviceVia = Wire.PeerVia;
export type DevicesMe = Wire.MeView;
export type FoundDevice = Wire.FoundView;
export type DeviceAsk = Wire.AskView;

export type BarRecent = Wire.BarFeed['recent'][number];
export type BarSnoozed = Wire.BarFeed['snoozed'][number];

export type Draft = Wire.GhDraft;
export type DraftComment = Wire.GhDraftComment;
export type Reviewed = Wire.GhReviewed;
export type PrReview = Wire.GhPrReview;
export type PrFile = Wire.GhPrFile;
export type PrDetail = Wire.GhPrDetail;
export type PrComment = Wire.GhPrComment;

export type RoutePick = Wire.Pick;
export type StartPlace = Wire.Place;
export type TerminalMods = Wire.Mods4;
export type ListenRole = Wire.ListeningRole;

// ── Frontend-only types and runtime constants ───────────────────────────────────────────────

/** How a session's last reply ended (for insight badges). */
export type Ending = 'question' | 'blocked' | 'offer' | 'handoff' | 'waiting' | 'report';

/** Answers entered in a pending question form, keyed by question header. */
export type Answers = Record<string, string | string[]>;

/** Transient status note shown in the floating bar or notch. */
export interface BarNote {
  key: string;
  message: string;
  tone: 'error' | 'info';
}

export const LABEL_COLORS = ['gray', 'red', 'pink', 'purple', 'indigo', 'blue', 'teal', 'green'] as const;
export type LabelColor = (typeof LABEL_COLORS)[number];

export const DEVICES_OFF: Wire.DevicesCfg = {
  enabled: false,
  name: '',
  tailscale: true,
  iroh: true,
  remote_control: false,
  in_bar: true,
  port: 47471,
  automations: 'first',
};
