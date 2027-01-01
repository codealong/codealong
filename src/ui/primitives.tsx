// Small pieces from the Codealong design system, typed for the live board.
//
// Look here before writing one of these again: a dialog (`Dialog`), a list row (`Row`), a button
// (`Button`, `IconButton`), a segmented control (`Seg`), a checkbox (`CheckBox`), a chip (`Chip`, and `HarnessChip`,
// `WorktreeChip`, `PrChip` for what they name), a keycap (`Kbd`, which says a key as the
// platform has it), and `cx` for a class list. Closing on a press outside or on Escape is
// `useDismiss` (ui/useDismiss.ts). A window that needs one of them a little different gets a
// prop here, not a copy of its own: the same thing drawn twice drifts apart.

export { BAY_WORD, cx, Icon, Kbd, LaneGlyph, Mark, Marked, OneLine, PR_ICON, PR_WORD, Rich, SaidText, SessionEmblem, SessionGlyph, SideGlyph, STATUS_WORD, StatusGlyph, WaitsGlyph } from './primitives/glyphs';
export { BoxText, Button, CheckBox, Dialog, DialogHostContext, IconButton, PickChip, Seg, Select, Tabs, useDialogPlace, type DialogHost, type SegOption, type TabOption } from './primitives/controls';
export { AccountLabel, BoardPrs, BranchLabel, Chip, chipHandlers, Drift, driftWords, HarnessChip, MoreChip, PrChip, RepoChip, WorktreeChip, type ClickWait, type HoverHandlers } from './primitives/chips';
export { BayHeader, headerMenu, NavItem, PanelBack, ReorderHint, Row, rowMenu, SectionHeader, selects, type PanelBackTo } from './primitives/list';
