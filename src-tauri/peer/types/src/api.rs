//! What a device asks another for, and what comes back, as types both sides share: the engine
//! answers with them (its actions.rs) and a device that only watches reads them
//! (client.rs). A conversation page is built by the engine's adapters as its `transcript::Page`,
//! with borrowed strings; `Page` here reads one back, and the engine's tests check the two agree.

use serde::{Deserialize, Serialize};

use crate::model::Harness;

/// The requests, by name.
pub const SESSION_PAGE: &str = "session-page";
pub const SESSION_NEWER: &str = "session-newer";
/// Full output of a single clipped tool call (`params::ToolOutput`), read on demand when the call
/// is expanded in the panel; answering `ToolOutput`. Macs before 2026-12-10 refuse it as a request
/// they don't know.
pub const SESSION_TOOL_OUTPUT: &str = "session-tool-output";
pub const SESSION_PENDING: &str = "session-pending";
pub const SESSION_ANSWER: &str = "session-answer";
pub const SESSION_SEND: &str = "session-send";
pub const SESSION_ARCHIVE: &str = "session-archive";
pub const MARK_SEEN: &str = "mark-seen";
/// Marks sessions unread (`keys`): each is Your turn again, there and everywhere, until it's seen
/// or prompted. Macs before 2026-10-08 refuse it as a request they don't know.
pub const MARK_UNREAD: &str = "mark-unread";
/// Snoozes sessions (`keys`) until `until`, or wakes them with none: each leaves Needs you and
/// Your turn, there and everywhere, until then. Macs before 2026-10-09 refuse it as a request they
/// don't know.
pub const SESSION_SNOOZE: &str = "session-snooze";
/// Sets sessions that need you (`keys`) aside until their side conversations answer: each is out
/// of Needs you, there and everywhere, until its side conversation is done, then needs you again
/// as it did. Macs before 2026-11-10 refuse it as a request they don't know.
pub const SESSION_ASIDE: &str = "session-aside";
/// Quiets sessions (`keys`), or makes them heard again with `quiet` false: a quiet one's turns
/// don't wait on you, there and everywhere, and it waits on you only when it needs you. Macs
/// before 2026-10-09 refuse it as a request they don't know.
pub const SESSION_QUIET: &str = "session-quiet";
/// Puts labels on sessions (`keys`) and takes others off, there and everywhere: `add` by name (a
/// name the device's labels don't have is made one) or id, `remove` by id or name. The labels are
/// the ones todos wear on that device. Macs before 2026-11-09 refuse it as a request they don't
/// know.
pub const SESSION_LABEL: &str = "session-label";
/// Moves sessions (`keys`) to the top of what waits on you, or back to their places with `raised`
/// false: every queue goes to them first, there and everywhere, until you take them up. Macs
/// before 2026-10-29 refuse it as a request they don't know.
pub const SESSION_RAISE: &str = "session-raise";
/// Says the work of sessions (`keys`) is urgent, or clears it with `urgent` false, by your word:
/// each goes ahead of the rest every time it waits on you, there and everywhere, until its work is
/// finished or it's cleared. Macs before 2026-12-26 refuse it as a request they don't know.
pub const SESSION_URGENT: &str = "session-urgent";
/// Makes sessions (`keys`) Loud, or takes that off with `loud` false: each goes ahead every time it
/// waits on you, there and everywhere, until you say otherwise. One that was quiet no longer is, and
/// quieting one takes Loud off. Macs before 2026-12-28 refuse it as a request they don't know.
pub const SESSION_LOUD: &str = "session-loud";
/// Makes helpers (`keys`, `Session::helper`) sessions of your own: listed, waiting on you and
/// counted as any of yours, there and everywhere, for good. Macs before 2026-10-10 refuse it as a
/// request they don't know.
pub const SESSION_OWN: &str = "session-own";
/// Pins sessions (`keys`) at the top of the pinned ones, or unpins them with `pinned` false, as
/// the Sessions view's Pin does there. Macs before 2026-10-13 refuse it as a request they don't
/// know.
pub const SESSION_PIN: &str = "session-pin";
pub const SEARCH: &str = "search";
/// On-demand cursor-paginated query over archived sessions kept off live peer feeds for peers
/// that advertise `proto::ARCHIVED`. Macs before `proto::ARCHIVED` still include archived rows
/// inline in `FeedMsg::lanes` and refuse this request as unknown.
pub const ARCHIVED_SESSIONS: &str = "archived-sessions";
/// One computer's local ledger summaries, on demand while the Analytics window is open.
pub const LEDGER_REPORT: &str = "ledger-report";
/// A machine's heartbeat, for its card on another: its last couple of minutes' model calls and its
/// network's rate, asked every couple of seconds while the card is up. It takes nothing and answers
/// the engine's `pulse::Pulse`.
pub const MACHINE_PULSE: &str = "machine-pulse";
/// What the same card says of the machine's last hour and day, answering the engine's `pulse::Card`,
/// without the session it's busiest with.
pub const MACHINE_PULSE_CARD: &str = "machine-pulse-card";
pub const START_OPTIONS: &str = "start-options";
pub const START: &str = "start";
/// Where `codealong start` run on the device would start a session, and on what
/// (`params::StartPick`), answering the `StartSpec` to send it as `start`: the command on another
/// device asks it first (`codealong start --device`), so the device picks by its own folders,
/// settings and usage. Macs before 2026-10-20 refuse it as a request they don't know.
pub const START_PICK: &str = "start-pick";
/// A helper start carries its agent parent. Older peers must never take it as a plain start.
pub const HELPER_START: &str = "helper-start";
/// A session's words and its return address, always attributed to an agent.
pub const AGENT_MESSAGE: &str = "agent-message";
/// Which of its boundaries keeps a session or a bot (`key`), for the card of a message leaving
/// another machine's boundary for it (`CrossingThere::kept`), answering `SessionBoundary`. Only a
/// machine that says `proto::LET_OUT` has it.
pub const SESSION_BOUNDARY: &str = "session-boundary";
pub const HELPER_DONE: &str = "helper-done";
/// A user-requested move or edit of a wake schedule from another linked computer.
pub const BOT_HOME: &str = "bot-home";
/// A linked desktop window's chat or answer, separate from agent requests.
pub const BOT_DESKTOP: &str = "bot-desktop";
/// The reply a session Codealong runs (over ACP) is writing, as it stands.
pub const SESSION_STREAM: &str = "session-stream";
/// The sessions whose replies to send this connection as they're written (`Msg::Stream`), in
/// place of the ones before; `keys` empty stops them.
pub const SESSION_WATCH: &str = "session-watch";
/// Stops the turn a session is taking (one whose feed says `stoppable`), answering what happened
/// in a sentence. Macs before 2026-09-29 stop only sessions Codealong runs, and answer null.
pub const SESSION_CANCEL: &str = "session-cancel";
/// Sends a message its harness holds until the session's turn ends (`id`, one of
/// `Session::queued`) into the turn it's taking now, and takes it out of what's held, as Steer
/// beside a queued message in the Codex app does; answering what happened in a sentence. Macs
/// before 2026-10-20 refuse it as a request they don't know.
pub const SESSION_STEER: &str = "session-steer";
/// Takes a message its harness holds until the session's turn ends (`id`, one of
/// `Session::queued`) out of what's held, so it never goes, as the trash beside a queued message
/// in the Codex app does; answering `Unqueued`. Macs before 2026-10-29 refuse it as a request
/// they don't know.
pub const SESSION_UNQUEUE: &str = "session-unqueue";
/// Discards a message held in Codealong's outbox (`id`, one of `Pending::held`) while a session
/// waits on its user to answer a prompt, so it isn't sent once the prompt is answered.
pub const SESSION_DISCARD_HELD: &str = "session-discard-held";
/// Answers a session's open question (`pending_id`) with a message held in Codealong's outbox
/// (`held_id`, one of `Pending::held`), atomically clearing it from the outbox so it isn't sent
/// a second time once the question resolves.
pub const SESSION_USE_HELD: &str = "session-use-held";
/// Acknowledges that a window saved the listed `Session::returned_queued` message ids to the
/// session's reply box draft, so the server may drop those ids from `Hosted::returned` and
/// `hosted.json`.
pub const SESSION_ACK_RETURNED: &str = "session-ack-returned";
/// The last of what a command a session left running in the background printed (`id`, one of
/// `Session::tasks`), as its machine reads it: the file its harness writes it to, or what its
/// record says the agent read of it; answering a string. Machines before 2026-11-12 refuse it as
/// a request they don't know.
pub const SESSION_TASK_OUTPUT: &str = "session-task-output";
/// Stops a command a session left running in the background (`id`, one of `Session::tasks`):
/// ends its process and what it started, and its harness tells the agent it ended; answering a
/// sentence. Machines before 2026-11-12 refuse it as a request they don't know.
pub const SESSION_TASK_STOP: &str = "session-task-stop";
/// Runs a command for a session (`key`), as `!` in its box or Run on a shell block in its
/// conversation does on its machine (`params::RunCommand`): in a terminal under the session or a
/// tab of your terminal app there, as you, and the session is told what it printed once it ends;
/// answering a sentence. Only you ask for it: at that machine, from your phone, or from another
/// of your Macs' windows when both say `proto::MAC_RUN`; never the command, where an agent may
/// have asked. Machines before 2026-11-15 refuse it as a request they don't know.
pub const SESSION_RUN: &str = "session-run-command";
/// The terminals of Codealong's own under a session (`params::Session`), each as a
/// `terminal::Tab`, the one whose question the session waits on you for marked `waits`. Macs
/// before `proto::TERMINALS` refuse it as a request they don't know.
pub const SESSION_TERMINALS: &str = "session-terminals";
/// Sends this connection a terminal of a session's screen as it changes (`params::TerminalWatch`,
/// `proto::Msg::Terminal`): a whole frame first, then what changed. A watch lapses unless it's
/// said again within `terminal::WATCH_FOR`; `on` false stops it. Asked only of a Mac that says
/// `proto::TERMINALS`, by a device that says it too.
pub const TERMINAL_WATCH: &str = "terminal-watch";
/// Types into a terminal of a session's (`params::TerminalInput`): keys and text, as the Mac's
/// drawer sends them, or a paste, answering false when a paste was held back because it would run
/// commands as it's pasted, which `force` sends anyway. Only you type: at the Mac, from your phone,
/// or from another of your Macs' windows when both say `proto::MAC_TERMINALS`; never the command,
/// here or on another Mac, where an agent may have asked.
pub const TERMINAL_INPUT: &str = "terminal-input";
/// Opens a new shell under a session, in the folder it works in (`params::TerminalOpen`),
/// answering its `terminal::Tab`. Only you open one, as with `TERMINAL_INPUT`.
pub const TERMINAL_OPEN: &str = "terminal-open";
/// Sizes a terminal of a session's to a device's screen (`params::TerminalResize`), as a window
/// showing it does, which redraws it for that size there too. Only you, as with `TERMINAL_INPUT`.
pub const TERMINAL_RESIZE: &str = "terminal-resize";
/// A terminal of a session's as text (`params::TerminalRead`): what's selected in it, or with
/// `all` everything it holds, scrollback included; answering a string, or null with nothing
/// selected. Read as its screen is, and asked only of a Mac that says `proto::MAC_TERMINALS`.
pub const TERMINAL_READ: &str = "terminal-read";
/// Closes a terminal under a session (`params::TerminalClose`), hanging up on what runs in it, as
/// a drawer's × does; not the one the session itself runs in. Only you, as with `TERMINAL_INPUT`,
/// and asked only of a Mac that says `proto::MAC_TERMINALS`.
pub const TERMINAL_CLOSE: &str = "terminal-close";
/// What a new terminal's shell on the machine takes as a command's first word: the programs on
/// its PATH and the shell's own, answering a list of names. A block in a reply with no language
/// gets Run where each of its lines starts with one. Machines before 2026-11-15 refuse it as a
/// request they don't know.
pub const SHELL_COMMANDS: &str = "shell-commands";
/// Where what you typed goes, as the quick panel suggests it: Jev's answer about this device's
/// board (`Route`). Macs before 2026-09-29 refuse it as a request they don't know.
pub const ROUTE: &str = "route";
/// Names a session (`key`, `name`) where its harness keeps its name. Macs before 2026-09-30
/// refuse it as a request they don't know.
pub const SESSION_RENAME: &str = "session-rename";
/// Gives a session an emblem by hand (`params::Emblem`): an emoji, a picture, or with `reset` the
/// one its Mac gives it back; with none, only says what it shows. Answers `EmblemShown`. Macs
/// before 2026-12-12 refuse it as a request they don't know.
pub const SESSION_EMBLEM: &str = "session-emblem";
/// Draws a session's emblem now and gives it the picture (`params::EmblemDraw`), which takes a
/// minute or so and an image turn of the asked Mac's drawing account. Answers `EmblemShown`. Macs
/// before 2026-12-12 refuse it as a request they don't know.
pub const SESSION_EMBLEM_DRAW: &str = "session-emblem-draw";
/// How a message sent to a session would reach it (`Way`), or null for one Codealong runs itself.
/// Macs before 2026-09-30 refuse it as a request they don't know.
pub const SESSION_WAY: &str = "session-way";
/// Forks a session (`key`) into a copy that goes on without a window, on `prompt` when there's
/// one, answering `Started`. Macs before 2026-09-30 refuse it: their forks open in a terminal,
/// which needs someone at the Mac.
pub const SESSION_FORK: &str = "session-fork";
/// Forks a session (`key`) from before a prompt of yours, your edit of it in its place: a copy of
/// its conversation up to just before the prompt whose item has `cursor` goes on without a window,
/// on `prompt`, answering `Started`. The session itself is left as it is. Its own request, not a
/// field of `session-fork`, which a Mac before 2026-10-20 would take and fork the whole
/// conversation; such a Mac refuses this as a request it doesn't know.
pub const SESSION_EDIT: &str = "session-edit";
/// Goes on with a session that isn't running (`key`) where `resume` says, on `prompt` when
/// there's one, answering how it went as a send does (`Sent`). A `session-send` to one goes on
/// in a terminal. Macs before 2026-10-06 refuse it as a request they don't know.
pub const SESSION_RESUME: &str = "session-resume";
/// Switches a running session (`key`) to another of its account's models (`model`), for that
/// session alone, answering what happened in a sentence. Macs before 2026-10-06 refuse it as a
/// request they don't know.
pub const SESSION_MODEL: &str = "session-model";
/// Switches a running session (`key`) to another of its account's effort levels (`effort`), for
/// that session alone, answering what happened in a sentence. Macs before 2026-10-14 refuse it as
/// a request they don't know.
pub const SESSION_EFFORT: &str = "session-effort";
/// Switches a session its Mac runs itself (`key`) to another of the modes its agent offers
/// (`mode`, one of `Session::modes` by its id), for that session alone, answering `ModeSwitched`;
/// from 2026-10-22, also one in a terminal that Mac presses Shift+Tab in. Macs before 2026-10-14
/// refuse it as a request they don't know.
pub const SESSION_MODE: &str = "session-mode";
/// Turns Codealong's automatic acceptance of tool-call permission requests on or off for a hosted
/// session (`params::AcceptAll`). User-only, never callable by an agent, and refused for a bot
/// set to ask first. Macs before 2026-12-25 refuse it as a request they don't know.
pub const SESSION_ACCEPT_ALL: &str = "session-accept-all";
/// Done with a session (`key`): it ends as far as its Mac can end it without ending more than it
/// (its terminal tab closes, its background job stops), and is marked seen and archived,
/// answering `Done`. Work under way holds it unless `stop` ends that too. Macs before 2026-10-07
/// refuse it as a request they don't know; the Mac asking then marks it seen and archives it.
pub const SESSION_DONE: &str = "session-done";
/// Arms or disarms marking a session done once its current turn finishes without follow-up work
/// (`params::DoneAfter`). Macs before 2026-12-19 refuse it as a request they don't know.
pub const SESSION_DONE_AFTER: &str = "session-done-after";
/// Suggests replies for a session (`key`): its box shows them, to send with a click, until
/// something is sent to it or a turn of its starts. No `replies` takes them away. They're shown,
/// never sent by themselves, so another device may suggest them as it may name a session. Macs
/// before 2026-10-09 refuse it as a request they don't know.
pub const SESSION_SUGGEST: &str = "session-suggest";
/// Tags a session (`key`) with an agent's read of where it stands (`params::Tag`), which stands
/// over Jev's for the same moment: whether its last reply asks its user something, how far the
/// work got, whether it's finished, how risky what it waits on looks, what a command it left
/// running does. No field takes the tag away. It changes only how the session is listed, so
/// another device may tag it as it may name a session. Macs before 2026-10-12 refuse it as a
/// request they don't know.
pub const SESSION_TAG: &str = "session-tag";
/// A PR's description, reviews, comments and changed files (`repo`, `number`), as the device's
/// `gh` reads them from GitHub, answering `pr::Detail`. Macs before 2026-10-10 refuse it as a
/// request they don't know, as they do the other PR requests.
pub const PR_DETAIL: &str = "pr-detail";
/// What a PR's merge box offers you (`repo`, `number`), answering `pr::MergeBox`.
pub const PR_MERGE_BOX: &str = "pr-merge-box";
/// Reviews a PR as you on GitHub (`repo`, `number`, `verdict`, `body`): approves it, comments on
/// it, or asks for changes, submitting your draft review of it when there's one and it's the one
/// the asking device showed (`draft`), answering `pr::Reviewed`.
pub const PR_REVIEW: &str = "pr-review";
/// Posts your answers to what a PR asks you (`params::PrAnswer`, `pr::PrCard::asked`) as one comment
/// of yours on it, in the words your phone showed you, and puts the questions away. Only your phone
/// asks for it, never another computer, where an agent may have asked, and only of one that says
/// `proto::PHONE_ASKS`.
pub const PR_ANSWER: &str = "pr-answer";
/// Puts questions a PR asks you away there without a word (`params::PrQuestionsAway`): nobody is told.
/// Your phone's to ask, as `PR_ANSWER`.
pub const PR_QUESTIONS_AWAY: &str = "pr-questions-away";
/// Does one thing the merge box does to a PR as you on GitHub (`repo`, `number`, `id`, `op`):
/// merges it, turns auto-merge on or off, queues it, updates its branch, takes it out of draft or
/// deletes its branch, answering `pr::Merged`.
pub const PR_MERGE: &str = "pr-merge";
/// Snoozes your review of PRs (`keys`, `owner/name#number`) until `until`, or wakes it with none:
/// out of what waits on you there and everywhere until then. Kept on the device asked.
pub const PR_SNOOZE: &str = "pr-snooze";
/// Keeps an image you'll send a session or start one with (`name`, `data`: its bytes in base64),
/// as a paste into the Mac's reply box does, answering `Kept`: how a prompt refers to it
/// (`![name](images/<hash>.<ext>)`), which the device asked turns into the agent's way to the
/// image as the prompt goes, whatever the harness. Macs before 2026-10-10 refuse it as a request
/// they don't know.
pub const IMAGE_KEEP: &str = "image-keep";
/// The biggest image `image-keep` takes, and `image-read` answers: in base64, in a request or an
/// answer, it stays well inside a line (`proto::MAX_LINE`).
pub const IMAGE_MAX_BYTES: usize = 20 * 1024 * 1024;
/// Keeps any other file you'll send a session or start one with, as `image-keep` keeps an image and
/// answering as it does, with the file under `files/<hash>/<name>`. Machines before 2026-12-31
/// refuse it as a request they don't know.
pub const FILE_KEEP: &str = "file-keep";
/// The biggest file `file-keep` takes: it goes in one line, as an image does.
pub const FILE_MAX_BYTES: usize = IMAGE_MAX_BYTES;
/// An image a prompt refers to (`path`, `images/<hash>.<ext>`), answering `Image`. Only images
/// Codealong kept are read.
pub const IMAGE_READ: &str = "image-read";
/// A file a session's agent handed you (`params::SentFile`: one of those a call lists, `Item::sent`),
/// a part at a time (`FILE_PART_BYTES`), answering `FilePart`. Named by the call, not by its path:
/// the device asked reads which file that is from the session's own record, so nothing else there
/// can be read through it. Devices before 2026-12-11 refuse it as a request they don't know. A
/// picture an agent's reply shows (`![alt](/full/path.png)`) is named by the path the reply writes
/// (`params::SentFile::path`), which the device asked finds among that reply's pictures in the
/// same record: only of a Mac that says `proto::SENT_PICTURES`. With `proto::HTML_ASSETS`, a
/// device may also ask for a relative asset of an HTML file. The sender checks both the session
/// record for the page and the page for that asset. A Mac that says `proto::SESSION_FILES` also
/// reads a file inside a folder the session named (`params::SentFile::entry`), what a Markdown
/// file it named names in turn, and every other file the item writes a path to; and, asked for
/// by its user (`params::SentFile::asked`), one macOS asks about first, which every other ask
/// is refused.
pub const SENT_FILE: &str = "session-sent-file";
/// The most of a file one `session-sent-file` answers with.
pub const FILE_PART_BYTES: usize = 1024 * 1024;
/// Removes a worktree (`key`, its lane's id) when nothing in it would be lost (the lane's
/// `cleanup`), through the repo's own teardown when it declares one, answering `Removal`; with
/// `dry_run`, only says whether it can go and what would run; with `discard`, Delete worktree's
/// (cleanup.rs `discard`). It can't be undone, so another device needs remote control. Macs
/// before 2026-10-12 refuse it as a request they don't know.
pub const WORKTREE_REMOVE: &str = "worktree-remove";
/// The skills a session (`key`) could be asked to run by name, for its box's `/` list: its
/// folder's and its account's, as its machine reads them, answering the engine's `skills::Listed`.
/// Machines before 2026-10-23 refuse it as a request they don't know, and their sessions' boxes
/// list none.
pub const SESSION_SKILLS: &str = "session-skills";
/// Asks a session's side conversation (`key`, `text`): a throwaway copy of its conversation
/// answers on its machine, and the session carries on, unaware, answering the `Side` with the
/// question in it. The copy may do what the session may without asking, so another device needs
/// remote control. A device that says it knows `proto::SIDES` is sent each change to a session's
/// side conversations as `Msg::Side` once it has asked about them here (this, `SIDE_GET`,
/// `SIDE_PAST`, `SIDE_CLOSE`), for as long as it stays connected: the answer comes that way.
/// Machines before 2026-10-23 refuse these as requests they don't know.
pub const SIDE_ASK: &str = "side-ask";
/// Closes a session's side conversation (`key`): a copy that's answering answers what it was
/// asked and then ends, and what was said is kept to read (`SIDE_PAST`).
pub const SIDE_CLOSE: &str = "side-close";
/// A session's open side conversation (`key`), answering `Side`, or null for none.
pub const SIDE_GET: &str = "side-get";
/// The side conversations kept for a session (`key`), the latest first, answering a list of
/// `SideKept`: the open one too, as far as it's been answered, and the ones closed and still
/// answering as they are.
pub const SIDE_PAST: &str = "side-past";
/// Forgets one of a session's kept side conversations (`key`, `id`), stopping it if it was closed
/// and is still answering.
pub const SIDE_FORGET: &str = "side-forget";
/// Stops a session's running side conversation turn (`key`, optional `from` for a closed one
/// still answering), draining and returning any queued question texts (`Vec<String>`).
pub const SIDE_STOP: &str = "side-stop";
/// Removes a queued question from a session's side conversation (`key`, `id`), returning its
/// question text (`String`) so the caller can edit or discard it.
pub const SIDE_UNQUEUE: &str = "side-unqueue";
/// Sends a queued question immediately in a session's running side conversation (`key`, `id`),
/// steering or interrupting the active turn and returning the updated `Side`.
pub const SIDE_STEER: &str = "side-steer";
/// Has a session (`key`) listen to what `ask` names, or with `on` false ends its listening (the
/// engine's listen.rs, its `params::Listen`), hearing with the ear of the Mac that asks: that Mac
/// hears its microphone and what it plays, where you are, and this one runs the listening of its
/// session (`ears::Ears`). Asked only of a Mac that says it knows `proto::EARS`; one from before
/// refuses it as a request no device makes.
pub const SESSION_LISTEN: &str = "session-listen";
/// From the Mac whose session listens (`SESSION_LISTEN`) to the Mac whose ear it hears with:
/// start hearing for listening `listening` of session `key`, as asked (`sources`, `locale`,
/// `hints`), or start again after its helper stopped or the two lost each other. The Mac asked
/// does only for a listening its own windows asked for, of that Mac's session, and hands what it
/// hears over as `ears::Ears::Heard`.
pub const EAR_START: &str = "ear-start";
/// From the Mac whose session listens to the Mac whose ear it hears with: stop hearing for
/// listening `listening`, for good (`done`) once it has ended, when that Mac forgets it was asked
/// for it; for now otherwise. It answers once the last words heard are on their way.
pub const EAR_STOP: &str = "ear-stop";
/// Where a session's (`key`) listening stands, as the engine's listen.rs `tail` has it, for a
/// window at another Mac that starts showing it. Null for a session that never listened.
pub const LISTENING_TAIL: &str = "listening-tail";
/// Who a call to a session or a bot (`key`: its session's, or `bot:<id>`) would be with, and on whose
/// voice (`calls::CallPlan`), or why there can't be one: for the one calling to say before it calls
/// (the engine's call.rs). Asked, as the other three are, by a phone, of a Mac that says it knows
/// `proto::PHONE_CALLS`; or by a window of another Mac, where both say `proto::MAC_CALLS`.
pub const CALL_PLAN: &str = "call-plan";
/// Calls `key` from the device whose WebRTC `offer` it is (`params::CallStart`): its voice's answer and
/// the call (`calls::CallAnswer`). The sound goes between that device and the voice's provider.
pub const CALL_START: &str = "call-start";
/// How a call this device is on stands (`params::CallNow`), once it's changed since `seen`, or after
/// some seconds as it was (`calls::CallStands`). Asked again each time it's answered, which is also how
/// that Mac knows the one calling is there: a call ends once it hasn't been asked for a while.
pub const CALL_NOW: &str = "call-now";
/// Hangs up a call (`params::CallEnd`).
pub const CALL_END: &str = "call-end";
/// On a talk with the queue (`calls::CallQueue`): stops something it's about to do, or has it done
/// now, or takes it to another row (`params::CallQueue`). Of a Mac that says `proto::QUEUE_TALK`.
pub const CALL_QUEUE: &str = "call-queue";
/// Signs one of the device's accounts in (`params::AccountSignIn`) for you at another device: its
/// harness's own sign-in runs there, out of sight, and the answer (`SignInRun`) carries the page it
/// prints for a browser anywhere, where you sign in with the provider. The sign-in is made and kept
/// on the device asked and never leaves it. Asked again for the same account, it starts afresh.
/// It signs an account in as whoever signs in on the page, so another device needs remote
/// control. Machines before 2026-12-04 refuse these as requests they don't know.
pub const ACCOUNT_SIGN_IN: &str = "account-sign-in";
/// Hands a running sign-in (`params::SignInStep`, `id`) the code its page gave you (`code`),
/// answering the `SignInRun` once its harness has taken it or turned it down.
pub const ACCOUNT_SIGN_IN_CODE: &str = "account-sign-in-code";
/// How a running sign-in (`id`) stands, answering its `SignInRun`.
pub const ACCOUNT_SIGN_IN_STATE: &str = "account-sign-in-state";
/// Stops a running sign-in (`id`) that isn't done.
pub const ACCOUNT_SIGN_IN_CANCEL: &str = "account-sign-in-cancel";
/// A linked phone reads open or completed todos, as a list of `TodoCard`s.
pub const TODO_LIST: &str = "todo-list";
/// Creates or changes a todo from your phone, answering once the board shows it.
pub const TODO_CHANGE: &str = "todo-change";
/// A page of one of the device's bots' conversations (`params::BotPage`), as its windows read one,
/// answering `bots::BotConversation`. It hands over what the bot's sessions said, so a machine
/// outside a boundary group the bot or its sessions run in is refused it, as it is a session's
/// conversation; your phone isn't. The bots themselves come in the feed (`FeedMsg::bots`), to a
/// device that says `proto::BOTS`. Macs before 2026-12-10 refuse these as requests they don't know.
pub const BOT_CONVERSATION: &str = "bot-conversation";
/// Writes to one of the device's bots (`params::BotSend`), as its box in a window there does:
/// its session gets it once it can, or a session starts for it. It goes as yours, so only your
/// phone asks for it, never another machine, where an agent may have asked. Answers
/// `bots::BotSent`.
pub const BOT_SEND: &str = "bot-send";
/// Answers a bot's open question (`params::BotAnswer`), as its question card in a window there
/// does: your words, one of its choices or your own, go to it as yours, the question with them.
/// Refused when that question has been answered since, or the bot asked another; only your phone
/// asks for it, as `BOT_SEND`. Answers `bots::BotSent`.
pub const BOT_ANSWER: &str = "bot-answer";
/// Pauses one of the device's bots, so the schedules that wake it are skipped, or resumes it
/// (`params::BotPause`), as its menu in a window there does: what you and other sessions write
/// still reaches it. Only your phone asks for it, as `BOT_SEND`. Answers `bots::BotChanged`. A
/// Mac from before it (2026-12-10, after `BOT_SEND`) refuses it as a request it doesn't know.
pub const BOT_PAUSE: &str = "bot-pause";
/// Starts a bot's session afresh (`params::BotFresh`), as Start afresh in a window there does: a
/// new session takes over now, going on from its notes, and the one it had is marked done once
/// the new one has shown; with no session, one starts. Only your phone asks for it, as
/// `BOT_SEND`. Answers `bots::BotChanged`. A Mac from before it refuses it, as `BOT_PAUSE`.
pub const BOT_FRESH: &str = "bot-fresh";
/// Dismisses one of a bot's open asks (`params::BotDismiss`), as Dismiss on its ask in a window
/// there does: the ask closes in its conversation and the bot is told, quietly, to drop it.
/// Refused when it's been answered or dismissed since. Only your phone asks for it, as
/// `BOT_SEND`. Answers `bots::BotChanged`. A Mac from before it refuses it, as `BOT_PAUSE`.
pub const BOT_DISMISS: &str = "bot-dismiss";
/// Archives the sessions you kept checked on a bot's ask that offers some (`params::BotAskArchive`,
/// `bots::AskArchive`), as its card in a window there does: each is checked again first, the ask is
/// answered with what came of it, and the bot is told. Only your phone asks for it, as `BOT_SEND`, and
/// only of a machine that says `proto::PHONE_ASKS`; another computer's window has `BOT_DESKTOP`.
/// Answers `bots::BotChanged`.
pub const BOT_ASK_ARCHIVE: &str = "bot-ask-archive";
/// Merges the PR one choice of a bot's ask does (`params::BotAskMerge`, `bots::AskMerge`), or puts it in
/// its queue, as that choice's own button in a window there does: GitHub is asked again first, and it
/// goes only at the commit the ask shows, with its reviews and required checks as GitHub needs them. The
/// ask is answered with what came of it and the bot is told; a refusal leaves it open. It merges as you
/// through the machine's `gh`, so only your phone asks for it, as `BOT_SEND`, never another computer,
/// where an agent may have asked, and only of a machine that says `proto::PHONE_MERGES`. Answers
/// `bots::BotChanged`.
pub const BOT_ASK_MERGE: &str = "bot-ask-merge";
/// Your phone says where Apple's push service takes what the machine asked tells it
/// (`params::NotifyMe`), or that it takes none any more, for the ordinary notifications
/// `[notifications]` there sends through Codealong's own app (the engine's phonepush.rs). Kept with
/// the phone's link there, so unlinking forgets it. Asked each time the phone connects, only of a
/// Mac that says `proto::PHONE_NOTICES`, and taken only from a phone or a tablet. Answers
/// `NotifyStands`.
pub const NOTIFY_ME: &str = "notify-me";

/// What each request carries, as its makers write it (the engine's windows and command, and a
/// device that only watches, client.rs) and the device asked reads it (the engine's actions.rs).
/// `key` is the session's key as the device asked knows it: a window's own request leaves it
/// out, and the engine adds it when the request goes to another device. Every field reads as
/// empty when it's missing, as the requests of older devices may leave it out. Where makers
/// once wrote a request differently, the shape is the engine's windows', which every Mac has
/// read from other Macs (`answers: null`, `now: false`, which Macs before them ignore).
pub mod files;
pub mod params;

pub use files::{FileAt, FileBundle, FileEntry, FileKind, FolderHolds, FolderList, FolderTree, SessionFiles, TreeFile, TreeFolder, BOT_SAID, FILE_STATS_MAX, NOTED, SESSION_FILES, SESSION_FILE_STAT, SESSION_FOLDER_LIST, SESSION_FOLDER_TREE};

/// Who may make a request of a device, as the device asked decides it (the engine's peers.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    /// Any linked device: it only reads.
    Read,
    /// Any linked device: it changes how a session is listed there (seen, archived, named), not
    /// what an agent does.
    Organize,
    /// Only with remote control on at the device asked: it drives an agent (a prompt, an answer,
    /// a start, a stop), or acts as you on GitHub through the device's `gh` (a review, a merge).
    /// The device asked records each one in its devices.log.
    Control,
}

/// Every request, with who may make it. A request missing here is one a device doesn't know.
pub const REQUESTS: [(&str, Reach); 116] = [
    // A listening tells its session what's heard, as a prompt would.
    (SESSION_LISTEN, Reach::Control),
    // Hearing for a listening on the Mac that asks: the Mac asked turns its microphone on only for
    // a listening its own windows asked for (the engine's farear.rs), whatever the asking Mac's
    // settings, so this needs no more of it than a link.
    (EAR_START, Reach::Read),
    (EAR_STOP, Reach::Read),
    (LISTENING_TAIL, Reach::Read),
    (CALL_PLAN, Reach::Read),
    // What you say on a call is told its session as a prompt is, on an account's plan. How the call
    // stands is read, and it can be hung up whatever has been turned off since.
    (CALL_START, Reach::Control),
    (CALL_NOW, Reach::Read),
    (CALL_END, Reach::Read),
    (CALL_QUEUE, Reach::Control),
    (HELPER_DONE, Reach::Control),
    (HELPER_START, Reach::Control),
    (AGENT_MESSAGE, Reach::Control),
    (SESSION_BOUNDARY, Reach::Read),
    (BOT_DESKTOP, Reach::Control),
    (BOT_HOME, Reach::Control),
    (SESSION_PAGE, Reach::Read),
    (SESSION_NEWER, Reach::Read),
    (SESSION_TOOL_OUTPUT, Reach::Read),
    (SESSION_PENDING, Reach::Read),
    (SESSION_WAY, Reach::Read),
    (SESSION_STREAM, Reach::Read),
    (SESSION_WATCH, Reach::Read),
    (SESSION_SKILLS, Reach::Read),
    (SESSION_TASK_OUTPUT, Reach::Read),
    (SIDE_GET, Reach::Read),
    (SIDE_PAST, Reach::Read),
    (SEARCH, Reach::Read),
    (ARCHIVED_SESSIONS, Reach::Read),
    (LEDGER_REPORT, Reach::Read),
    (MACHINE_PULSE, Reach::Read),
    (MACHINE_PULSE_CARD, Reach::Read),
    (START_OPTIONS, Reach::Read),
    (START_PICK, Reach::Read),
    (SHELL_COMMANDS, Reach::Read),
    (ROUTE, Reach::Read),
    (PR_DETAIL, Reach::Read),
    (PR_MERGE_BOX, Reach::Read),
    (IMAGE_READ, Reach::Read),
    (SENT_FILE, Reach::Read),
    // What a session's record names, and nothing else on its machine.
    (SESSION_FILES, Reach::Read),
    (SESSION_FILE_STAT, Reach::Read),
    (SESSION_FOLDER_LIST, Reach::Read),
    (SESSION_FOLDER_TREE, Reach::Read),
    (BOT_CONVERSATION, Reach::Read),
    (TODO_LIST, Reach::Read),
    (TODO_CHANGE, Reach::Control),
    (MARK_SEEN, Reach::Organize),
    (MARK_UNREAD, Reach::Organize),
    (SESSION_SNOOZE, Reach::Organize),
    (SESSION_ASIDE, Reach::Organize),
    (SESSION_QUIET, Reach::Organize),
    (SESSION_LABEL, Reach::Organize),
    (SESSION_RAISE, Reach::Organize),
    (SESSION_URGENT, Reach::Organize),
    (SESSION_LOUD, Reach::Organize),
    (SESSION_PIN, Reach::Organize),
    (SESSION_OWN, Reach::Organize),
    (SESSION_ARCHIVE, Reach::Organize),
    (SESSION_RENAME, Reach::Organize),
    // Only how it's shown, as its name is.
    (SESSION_EMBLEM, Reach::Organize),
    (SESSION_SUGGEST, Reach::Organize),
    (SESSION_TAG, Reach::Organize),
    (PR_SNOOZE, Reach::Organize),
    (PR_QUESTIONS_AWAY, Reach::Organize),
    // What the phone that asks is told, which it could read there anyway.
    (NOTIFY_ME, Reach::Organize),
    (SESSION_SEND, Reach::Control),
    (SESSION_ANSWER, Reach::Control),
    (SESSION_CANCEL, Reach::Control),
    (SESSION_STEER, Reach::Control),
    (SESSION_UNQUEUE, Reach::Control),
    (SESSION_DISCARD_HELD, Reach::Control),
    (SESSION_USE_HELD, Reach::Control),
    (SESSION_ACK_RETURNED, Reach::Control),
    // It ends a process an agent started, which the agent is then told of.
    (SESSION_TASK_STOP, Reach::Control),
    // It runs what it's given in a shell, as you; the machine asked takes it only from a phone.
    (SESSION_RUN, Reach::Control),
    // A terminal's screen and text are read as a session's conversation is; typing into one,
    // opening, sizing and closing one act as you there.
    (SESSION_TERMINALS, Reach::Read),
    (TERMINAL_WATCH, Reach::Read),
    (TERMINAL_READ, Reach::Read),
    (TERMINAL_INPUT, Reach::Control),
    (TERMINAL_OPEN, Reach::Control),
    (TERMINAL_RESIZE, Reach::Control),
    (TERMINAL_CLOSE, Reach::Control),
    // It runs the asked Mac's drawing account, on that account's usage, as a start does.
    (SESSION_EMBLEM_DRAW, Reach::Control),
    (START, Reach::Control),
    (SESSION_FORK, Reach::Control),
    (SESSION_EDIT, Reach::Control),
    (SESSION_RESUME, Reach::Control),
    (SESSION_MODEL, Reach::Control),
    (SESSION_EFFORT, Reach::Control),
    (SESSION_MODE, Reach::Control),
    (SESSION_ACCEPT_ALL, Reach::Control),
    (SESSION_DONE, Reach::Control),
    (SESSION_DONE_AFTER, Reach::Control),
    // A side conversation's copy acts as its session may; closing, stopping or forgetting one acts on its copy.
    (SIDE_ASK, Reach::Control),
    (SIDE_CLOSE, Reach::Control),
    (SIDE_FORGET, Reach::Control),
    (SIDE_STOP, Reach::Control),
    (SIDE_UNQUEUE, Reach::Control),
    (SIDE_STEER, Reach::Control),
    (PR_REVIEW, Reach::Control),
    (PR_ANSWER, Reach::Control),
    (PR_MERGE, Reach::Control),
    (IMAGE_KEEP, Reach::Control),
    (FILE_KEEP, Reach::Control),
    (WORKTREE_REMOVE, Reach::Control),
    // Whoever signs in on the page is who the account is then, there.
    (ACCOUNT_SIGN_IN, Reach::Control),
    (ACCOUNT_SIGN_IN_CODE, Reach::Control),
    (ACCOUNT_SIGN_IN_STATE, Reach::Control),
    (ACCOUNT_SIGN_IN_CANCEL, Reach::Control),
    // What's written to a bot drives its session, as yours.
    (BOT_SEND, Reach::Control),
    (BOT_ANSWER, Reach::Control),
    // So does pausing one, resuming it or starting it afresh.
    (BOT_PAUSE, Reach::Control),
    (BOT_FRESH, Reach::Control),
    // And dismissing its ask, which tells it to drop it.
    (BOT_DISMISS, Reach::Control),
    // So does answering one that offers to archive sessions.
    (BOT_ASK_ARCHIVE, Reach::Control),
    // And one that merges a PR, which acts as you on GitHub too.
    (BOT_ASK_MERGE, Reach::Control),
];

/// Whether a machine tells the phone that asked (`NOTIFY_ME`) what asks you something there.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct NotifyStands {
    /// Why it tells it nothing as it's set up now, in words for the phone to show under its name;
    /// none when it does.
    pub why: Option<String>,
}

/// What a machine tells your phone in one notification (the engine's phonepush.rs), which only the
/// phone reads: Apple's push service carries it under `sealed` in the push, beside general words
/// that show if it can't be opened. It's this as JSON, under ChaCha20-Poly1305 with the key the
/// phone made for that machine (`params::NotifyMe::seal`), as base64 of the 12-byte nonce, the text
/// and the 16-byte tag, which is what CryptoKit calls combined. `mac` beside it is the machine's
/// short id, which says whose key opens it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// What a tap opens in the app: `codealong://session/@<short>:<key>`, or `codealong://queue`.
    pub link: String,
    /// The project of every session it's about, as the phone's Queue has it, for a Focus that narrows
    /// Queue to some; empty when they're in several.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub project: String,
}

/// What a session shows beside its title once `SESSION_EMBLEM` is done: its emblem, none while it
/// has none, and whether it's one given by hand, which shows whatever kind of emblem is on.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct EmblemShown {
    pub emblem: Option<crate::model::Emblem>,
    pub given: bool,
}

/// Who may make `method` of a device; None for a request this crate doesn't know.
pub fn reach(method: &str) -> Option<Reach> {
    REQUESTS.iter().find(|(m, _)| *m == method).map(|(_, r)| *r)
}

/// The reply a session is writing, ahead of its record: one Codealong runs, as the Mac's acp.rs
/// has it (what it said since its last tool call, and the tool it's running, both empty once the
/// turn ends), or a Claude Code session's latest message as its plugin hands it over
/// (claude/live.rs), with no tool, until the record has it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    pub key: String,
    /// The reply so far since the turn's last tool call; empty when there's none.
    pub text: String,
    /// The tool it's running, as a line.
    pub tool: Option<String>,
}

/// A command you ran in a terminal for a session, as a conversation shows it (the engine's
/// transcript.rs `ran_shown`): the command and what it printed, rather than the words that told
/// the session (its terminal.rs `report_text`). A session's record carries it as a `you` item and
/// its `result`, a bot's conversation on the entry of yours that told it (`bots::BotEntry::ran`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct Ran {
    /// The command, clipped as a conversation shows one.
    pub command: String,
    /// It's whole, so it can run again (`cwd`, where it ran).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub shell: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// What it printed, when it printed anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// How it ended, when that's news: an exit status other than 0, printing nothing, output cut.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub note: String,
    /// It ended with a status other than 0, or none.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub failed: bool,
}

/// One thing said or done in a session, as a conversation page carries it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerItem"))]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub at: i64,
    /// `you`, `agent`, `tool` (a call, with its output when the record has it there), `result`
    /// (a call's output, by `id`), `codealong` (what Codealong sent by itself), `peer` (another
    /// session's message, whole) or `note` (compaction, a message held for you to allow…). A
    /// device that doesn't know a kind shows it as a note; Macs before 2026-10-14 sent another
    /// session's message as a note of its first line.
    pub kind: String,
    /// Prose for you, agent, peer and note; for a tool, a one-line label such as "Bash · `cargo test`".
    pub text: String,
    /// Who sent a `peer` message: the sending session's name, where its record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// That session's key on the session's Mac, where the message's byline gave it: a device
    /// names the sender as a link to its session. Macs before 2026-11-18 sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The id of the session's side conversation that sent a `peer` message (`Side::id`), where
    /// its byline gave it: a window links the sender to that side conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// A `peer` message its sender sent as an FYI (`codealong session send --fyi`), which waits
    /// on no answer: a window marks it so. Macs before 2026-12-04 sent none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// What a `codealong` message comes to in a line (`glance`), for its card, which opens to the
    /// whole of it. Macs before 2026-11-18 sent none, and one doesn't come with every message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glance: Option<crate::glance::Glance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A tool's whole input: the command, the file, the arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// What a shell command is for, in the agent's own words, where its harness has it say
    /// (Claude Code's `description`): a window's line for the call says it ahead of the command.
    /// Macs before 2026-12-24 sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// True when `output` was clipped from a longer record (`transcript::OUTPUT_MAX`): a window
    /// fetches the full output on demand when the call is expanded (`SESSION_TOOL_OUTPUT`). Macs
    /// before 2026-12-10 sent none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub output_clipped: bool,
    /// A call that failed, or on a reply of the agent's, the error that ended its turn, which its
    /// harness writes as one.
    #[serde(default)]
    pub failed: bool,
    /// This reply can only be copied through the end of its turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fork_after_turn: bool,
    /// A prompt of yours the session took back before its agent answered, so the agent never
    /// saw it (Claude Code, when a turn is stopped before any reply).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withdrawn: bool,
    /// A note where the turn was stopped, whose text says who stopped it when the session's Mac
    /// knows. A device from before it shows it as any other note.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
    /// Its provider's safety filter blocked a reply here: a note says so where the agent was told
    /// to try again, and what's left of a reply it blocked, or the error that ended the turn, is
    /// marked with it. A device from before it shows a note as any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<BlockedReply>,
    /// The questions a call asks you (Claude Code's `AskUserQuestion`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// Your answers to them, on the call's result: each question's text to what you picked or
    /// wrote, several where it took more.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub answers: std::collections::BTreeMap<String, Vec<String>>,
    /// What a call made or opened that has a page on the web (a Claude artifact), on the call's
    /// result; on a prompt of yours, the artifact it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The files a call handed you to look at (Claude Code's `SendUserFile`), on the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<SentFiles>,
    /// Said in the session this one was copied from, read on back into past where the copy
    /// starts: its `cursor` is a place in that session's record, so a device offers nothing that
    /// goes by its place in this one's (Fork from here, Rewind, putting it back). Macs before
    /// 2026-12-06 sent none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// Where its line starts in the record (or its message number); with `n`, unique in the session.
    pub cursor: u64,
    pub n: u32,
}

/// A reply a provider's safety filter blocked (`Item::blocked`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BlockedReply {
    /// The company whose filter it was ("Google"), where the session's model says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The model its harness switched it to after, by its id, where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_to: Option<String>,
}

/// Files a tool call handed you, which its line in the conversation lists for you to open.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SentFiles {
    /// Each file's full path on the session's Mac, as the call named them.
    pub files: Vec<String>,
    /// What the agent said with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// A page on the web that a tool call made or opened, which its line in the conversation links
/// to: an artifact Claude Code published.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub url: String,
    /// What the page is called.
    pub title: String,
    /// What the call did with it, in a word or two: "Published · version 3".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A page of a session's conversation, oldest first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerPage"))]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub items: Vec<Item>,
    /// Where the next page back ends; none at the session's start.
    pub before: Option<u64>,
    /// Where reading on, for what comes next, starts.
    pub after: u64,
}

/// Full output of a single tool call read on demand from a session's record (`SESSION_TOOL_OUTPUT`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub output: String,
    /// True when the output still exceeded the on-demand cap (`transcript::FULL_OUTPUT_MAX`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clipped: bool,
}

/// What a session waits on you for, when it's a tool call you can allow or deny.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// The request's own id: the tool call's (Claude Code) or the permission request's (OpenCode).
    /// An answer names it, so a request that changed meanwhile isn't answered by mistake.
    pub id: String,
    /// The tool call as a line, e.g. "Bash · `rm -rf build`".
    pub label: String,
    /// All of it: the command, the file and the change.
    pub input: Option<String>,
    /// Why Codealong can't answer it here, when it can't; the panel then offers to open it.
    pub cannot: Option<String>,
    /// It can also be allowed from now on (`Answer::Always`), not just this once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
    /// It can't be allowed just this once: its agent offers no answer that does (an Agent Client
    /// Protocol adapter needn't), so the windows offer no Allow, only Always where `always` says
    /// so. Devices that don't know it offer Allow, and it's refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_once: bool,
    /// It's a plan to approve (Claude Code's plan mode): `input` is the plan, in Markdown, to read
    /// as prose rather than as a command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// It's another session's message the session holds for you (Claude Code): `input` is the
    /// message, to read as prose; Allow delivers it and Deny drops it, which its sender is told.
    /// Devices that don't know it show it as a call to allow, which comes to the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub message: bool,
    /// The session a held message (`message`) is from, by its key, where its byline names one:
    /// the windows name the sender as a link to it. None from Macs before 2026-11-18.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// What `Answer::Always` adds, in a sentence, when Codealong can say: "Allows
    /// `Bash(npm test:*)` in this project, for you."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_rule: Option<String>,
    /// Questions it asks you (Claude Code's `AskUserQuestion`): they're answered with your picks
    /// (the `answers` of `session-answer`), not allowed. Devices that don't know them offer Allow
    /// and Deny, and an Allow is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// It's a command the session's agent asks to run in a terminal of yours (`codealong terminal
    /// run`): `input` is the command, which Allow runs in a new tab there, as you, and Deny
    /// refuses. It's asked every time, so there's no `always`, and only you allow it: at its Mac
    /// or from a phone, not from another Mac. Devices that don't know it show it as a call to
    /// allow, which comes to the same. None from Macs before 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalRun>,
    /// It's its harness asking, as the session exits, whether to keep the worktree it made for
    /// it (Claude Code's "Exiting worktree session", which Mark as done's `/exit` can bring up):
    /// `questions` has the one question, whose choices are all it takes, and Deny calls the exit
    /// off, leaving the session at its prompt. Devices that don't know it show it as questions,
    /// and words of your own for it are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exiting: bool,
    /// It's a dialog of its harness's own, read off the terminal it runs in (Claude Code's offer
    /// to make auto mode the default, a command's list of choices): `questions` has the one
    /// question, its title and what it says, whose choices are all it takes, picked there as you'd
    /// pick one; Deny presses Escape, which closes it as its own cancel does. Devices that don't
    /// know it show it as questions, and words of your own for it are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dialog: bool,
    /// It's the session's own agent asking to move the session to another account
    /// (`codealong session handoff me --to <account>` or `--mcp <service>`): `input` is its
    /// next-step prompt when given, Allow moves it there, and Deny keeps it on its current
    /// account. Only you allow it: at its Mac or from a phone, not from another Mac. Devices that
    /// don't know it show it as a call to allow, which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<MoveAsk>,
    /// It's another session's message held because this session isn't running (`wakeask.rs`):
    /// `input` is the message, `from_key` names its sender, Allow resumes the session and sends
    /// it, and Deny drops it and tells its sender. Only you allow it: at its Mac or from a phone,
    /// not from another Mac. Devices that don't know it show it as a held message to deliver
    /// (`message: true`), which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<WakeAsk>,
    /// It's the session's own agent asking to read another session that a boundary group keeps
    /// from it (`codealong session transcript`, letout.rs): Allow lets this session read that one
    /// from then on, and Deny keeps it in the group; its agent is told either way. Only you allow
    /// it: at its Mac or from a phone, not from another Mac. Devices that don't know it show it as
    /// a call to allow, whose `label` names the session and the group, which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<Crossing>,
    /// It's the session's own agent's message to a session outside the boundary group it's in
    /// (`codealong session send`, letout.rs), held for you: `input` is the message, Allow sends it
    /// on in Codealong's name, saying whose it is, resuming that session where it isn't running
    /// (`Crossing::wake`), and Deny keeps it in; its agent is told either way. Only you allow it: at
    /// its Mac or from a phone, not from another Mac. Devices that don't know it show it as a call
    /// to allow, which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<Crossing>,
    /// It's an MCP server asking you to open a link (Codex's ChatGPT apps asking you to sign in to
    /// one, or to reconnect it), which is this: `label` is what the server says of it and `input`
    /// the link again. Opening it is the asker's to do, not its agent's: the windows open it in
    /// the session's account's browser profile, and Allow then tells its agent you've been there,
    /// so it tries again; Deny declines. Devices that don't know it show a call to allow with the
    /// link to read, which Allow answers without opening it. None from Macs before 2026-12-17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Monotonic instance stamp for hosted ACP permissions/forms (`Permission::asked_at`), so
    /// answering a question card or side reply rejects a replacement form that reused the same
    /// connection-local JSON-RPC id (`form-1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<i64>,
    /// True when this prompt's questions cannot be answered by a free-text message (for example, a
    /// choices-only consent prompt or a structured MCP form with no companion free-text field):
    /// the UI omits "Use as answer" on held messages while keeping Discard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_message_answer: bool,
    /// Messages from other sessions or this session's side conversation held by Codealong's outbox
    /// while this session waits on you to answer a prompt (`outbox.rs`): shown on the pending card
    /// so you know they're waiting, can discard one, or (on a question) use one as the answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldMessage>,
}

/// A message held by Codealong's outbox while its target session waits on its user to answer a
/// prompt (`Pending::held`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HeldMessage {
    pub id: String,
    /// Who sent it: `"Side conversation"`, the sending session's title, `"Codealong"`, or
    /// `"Another agent"` when no session was named.
    pub from: String,
    /// The sending session's key on its Mac, when an agent session sent it (`SessionLink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The side conversation's record id, when the session's side conversation sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// What it says.
    pub text: String,
    /// When it was sent (epoch ms).
    pub at: i64,
}

/// Another session's message waiting for your OK to resume a stopped session (`Pending::wake`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WakeAsk {
    /// Where resuming will open it, as a phrase ("in the background", "in Codealong", "in Rex").
    pub place: String,
    /// True when this session skips permission prompts (or may) where the sending session doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalates: bool,
}

/// The session across a boundary group from the one whose agent asks: the one it would read
/// (`Pending::read`), or send to (`Pending::leaves`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Crossing {
    /// That session, by its key.
    pub key: String,
    /// What it's called.
    pub title: String,
    /// The boundary group between them.
    pub group: String,
    /// That session isn't running, so sending to it (`Pending::leaves`) resumes it with the
    /// message: where, and whether it skips permission prompts where this session doesn't. The
    /// `label` says both too, for devices that don't know this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<WakeAsk>,
    /// That session is on another of your machines (`Pending::leaves`): what the card says of it
    /// there. `label` names the machine too, for devices that don't know this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub there: Option<CrossingThere>,
}

/// What the card of a message leaving a boundary for a session on another of your machines says
/// beyond its text (the engine's letout/there.rs).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrossingThere {
    /// What that machine is called.
    pub machine: String,
    /// The account that session is on there; empty for a bot's.
    pub account: String,
    /// Whether a boundary there keeps that session.
    pub kept: KeptThere,
    /// It isn't running there, so that machine may ask you to resume it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// The pictures that go with the message, as they were when it was held.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileGoing>,
    /// Why it didn't go when you last sent it: it's held still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// How long it's held for you (epoch ms).
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub until: i64,
}

/// Which boundary keeps a session a message would go to on another machine, beside the one it
/// would leave here. Each machine has boundaries of its own, so they're the same by name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum KeptThere {
    Same { name: String },
    Other { name: String },
    None,
    /// That machine hasn't said: it's away, or from before `proto::LET_OUT`.
    #[default]
    #[serde(other)]
    Unsaid,
}

/// A picture a held message takes with it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileGoing {
    /// Its own name, as the message has it.
    pub name: String,
    /// How the message refers to it: `images/<hash>.<ext>`.
    pub path: String,
    #[cfg_attr(feature = "ts-bindings", ts(type = "number"))]
    pub size: u64,
}

/// What `SESSION_BOUNDARY` answers: the boundary that keeps it there, by name, if one does.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionBoundary {
    #[serde(default)]
    pub boundary: Option<String>,
}

/// Where a session's agent asks to move it (`Pending::move_to`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MoveAsk {
    /// Target account name in config.toml.
    pub account: String,
    /// Target harness name as shown to people (`"Claude Code"`, `"Codex"`, etc.).
    pub harness: String,
    /// MCP server or connector it asked to move for (`--mcp`), when named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<String>,
    /// True when the target account skips permission prompts where this session doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalates: bool,
    /// True when the move carries the full conversation natively (Claude → Claude), false for a
    /// handoff brief and full transcript file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
}

/// Where a command a session asks to run in your terminal would run (`Pending::terminal`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PendingTerminalRun"))]
#[serde(rename_all = "camelCase")]
pub struct TerminalRun {
    /// The folder it runs in, as the windows show a path (`~/…`).
    pub cwd: String,
    /// The terminal app its tab opens in (`Ghostty`).
    pub app: String,
}

/// A question an agent asks you, with choices to pick from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// Its text, which its answer is keyed by.
    pub question: String,
    /// A word or two naming it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub options: Vec<Choice>,
    /// More than one choice can be picked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multi_select: bool,
    /// It's a field of a form its agent asks you to fill in (the Agent Client Protocol's form
    /// elicitation, for a session Codealong runs), where what it takes is more than a pick or
    /// words of your own. None for the questions of a harness's own tool. Devices that don't know
    /// it offer a box for words to every question, and an answer the field doesn't take is
    /// refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<FormField>,
}

/// What a form's field takes (`Question::form`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    /// Its choices are all it takes, with no box for words of your own: a yes or no, or a field
    /// that offers only its choices.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choices_only: bool,
    /// The form doesn't go without an answer to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// What words it takes, where it takes some and not any: "A whole number", "An email address".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What's written for it is hidden as it's typed: a key, a password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "QuestionChoice"))]
pub struct Choice {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Marked by the asking bot/agent as its recommended option (rendered quietly beside the
    /// label, distinct from another session's sparkle suggestion).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub recommended: bool,
    /// What it would look like, to see before picking it (Claude Code's `options[].preview`: a
    /// mockup, a draft's words, a snippet of code or config), drawn as written, its lines and
    /// spacing kept. Devices that don't know it show the choice without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// Your answer to a pending request. `Always` is offered only where `Pending::always` says so;
/// devices from before it don't know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Allow,
    Deny,
    /// Allow this, and calls like it from now on.
    Always,
}

/// How a `session-mode` went: what happened, in a sentence, and the mode the session is in now,
/// by its id, which isn't always the one asked for (claude-agent-acp puts a session whose model
/// doesn't take Auto in Accept edits instead).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModeSwitched {
    pub message: String,
    pub mode: String,
}

/// How a prompt sent to a session went.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// One sentence for the panel: where the prompt went, or what to do next.
    pub message: String,
    /// The session or its app was opened for you to send it there, rather than sent.
    pub opened: bool,
    /// It couldn't be typed into the session's terminal, so it went another way, as `message`
    /// says: worth showing where a send usually goes without a word (the floating bar's peek).
    /// Missing from devices that don't know it yet.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub fell_back: bool,
    /// The way in failed after it may have put the prompt in the session (its terminal didn't
    /// confirm the typing, say), so it counts as sent without being sure, and `message` says
    /// where to look: sent again, the session could have it twice. Missing from devices that
    /// don't know it yet.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub uncertain: bool,
    /// The id its harness holds it under until the turn the session is taking ends (the Codex
    /// app's queue), as `Session::queued` lists it: it waits there while that has the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<String>,
    /// It went to the session's bot instead, as `message` says, which takes it in the session it
    /// keeps going now: nothing comes of it in this one, so a window stops showing it here and
    /// says where it went. Missing from devices that don't know it yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub to_bot: bool,
}

/// What taking a message out of what a session's harness holds did (`session-unqueue`).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Unqueued {
    /// One sentence for the thread: what was taken out, and what went back in.
    pub message: String,
    /// The others it held that went back in after it, where its harness gives back everything
    /// it holds at once (Claude Code): each under the id it has now, where that was found, for a
    /// window to go on showing one it sent as held (`Sent::queued`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requeued: Vec<Requeued>,
}

/// A held message that went back in after another was taken out (`Unqueued::requeued`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Requeued {
    /// Its id in `Session::queued` before.
    pub was: String,
    /// Its id there now.
    pub now: String,
}

/// An image or another file kept for a prompt (`image-keep`, `file-keep`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Kept {
    /// How a prompt refers to it: `![name](images/<hash>.<ext>)` or `[name](files/<hash>/<name>)`,
    /// on a line of its own.
    pub reference: String,
    /// `images/<hash>.<ext>` or `files/<hash>/<name>`, named by its bytes, so the same one twice is
    /// kept once.
    pub path: String,
}

/// An image a prompt refers to (`image-read`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Image {
    /// Its bytes, in base64.
    pub data: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
}

/// A part of a file an agent handed you (`session-sent-file`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FilePart {
    /// The part's bytes, in base64: none past the file's end.
    pub data: String,
    /// How big the whole file is now.
    pub size: u64,
    /// When it last changed, in ms: another in a later part than in the first means the parts are
    /// of two different files, to read again from the start.
    pub changed: i64,
}

/// What being done with a session came to (`session-done`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SessionDone"))]
#[serde(rename_all = "camelCase")]
pub struct Done {
    /// It was marked seen and archived. False when work under way held it, which `message` says,
    /// and nothing was done: asked again with `stop`, that ends too. False too when its harness
    /// asks something as it exits (whether to keep its worktree, `Pending::exiting`): it stays,
    /// and is archived once that's answered; asked again with `stop`, its terminal closes.
    pub done: bool,
    /// One sentence: what ended, or what's under way.
    pub message: String,
    /// Something didn't go as asked (a terminal left open, say), worth saying even where the
    /// session leaving its list says it was done.
    #[serde(default)]
    pub noted: bool,
}

/// A sign-in running on a device for you at another (`account-sign-in`): where it stands, and what
/// to do in a browser for it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct SignInRun {
    pub id: String,
    pub account: String,
    pub state: SignInState,
    /// The provider's page to sign in on, in a browser anywhere; empty until the harness prints it.
    pub url: String,
    /// A code to enter on that page (Codex's device code).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub code: Option<String>,
    /// The page gives a code to hand back (`account-sign-in-code`), as Claude Code's does.
    pub paste: bool,
    /// Why it failed, or the harness's last words, in a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub said: Option<String>,
}

/// Where a sign-in run stands.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum SignInState {
    /// Its harness hasn't printed the page yet.
    #[default]
    Starting,
    /// The page is out: it waits for you to sign in there (and hand back its code).
    Waiting,
    /// The code went in, and the harness is signing in with it.
    SigningIn,
    Done,
    Failed,
}

/// What removing a worktree came to (`worktree-remove`), or with `dry_run` would.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Removal {
    /// It's gone; with `dry_run`, it can go.
    pub removed: bool,
    /// One sentence: what was done, or why it stays.
    pub message: String,
    /// What ran, or would, in order: the repo's teardown or git's commands, then the harness's
    /// for a background job that held it. None for one that stays.
    #[serde(default)]
    pub steps: Vec<String>,
    /// It went, but not all as asked: the rest of the repo's teardown failed, or a job's record
    /// stayed. `message` says what, and it's worth showing where "removed" is said for several.
    #[serde(default)]
    pub noted: bool,
    /// What only it has, which keeps it (a dry run) or Delete threw away; none from older Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<crate::model::Lost>,
    /// A dry run's: when it was last used, archived sessions and its folder's making counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<i64>,
}

/// Where the copy a window opens stops. A first prompt has no history to copy, so the
/// window asks for the new prompt before starting the session.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ForkPoint {
    Latest,
    First { cursor: u64 },
    Before { cursor: u64 },
    Through { cursor: u64 },
}

/// How a message sent to a session would reach it, for its box to say before you send: the first
/// of its ways in that applies (the engine's send.rs `way_in`). Typing can still find no tab and
/// go another way, as the send then says.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Way {
    /// Typed into its tab or pane in this terminal: Ghostty, iTerm2, Terminal, Rex, tmux.
    Typed { app: String },
    /// Pasted into its background job by Claude Code's background service.
    Background,
    /// A message from Codealong on Claude Code's socket for messages between sessions.
    Message,
    /// It isn't running: a new tab in this terminal resumes it with the prompt.
    Resume { app: String },
    /// A Claude app session that isn't running: the app opens it with the prompt on the clipboard.
    ClaudeApp,
    /// A turn the Codex app starts, or, when it can't, the thread opens with the prompt filled in.
    CodexApp,
    /// Posted to OpenCode's service.
    Opencode,
    /// Nothing takes a prompt from outside: the app comes forward with it on the clipboard.
    Antigravity,
    /// Nothing takes a prompt from outside the Cursor app: it comes forward on the chat with it
    /// on the clipboard. Only a device that knows Cursor (`proto::CURSOR`) sees one of its chats
    /// to ask.
    Cursor,
    /// Sent to Aside Daemon through the `aside` CLI (`resume`, `queue`, or `steer`). Only a
    /// device that knows Aside (`proto::ASIDE`) sees one of its sessions to ask.
    Aside,
}

// ---- side conversations (`side-ask`, `side-get`, `side-past`, `Msg::Side`) ----

pub use crate::side::{Side, SideKept, SideTurn};

/// A todo as its Mac lists it. The description keeps attachment references as written,
/// with neither local paths substituted nor files sent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TodoCard {
    pub id: String,
    pub title: String,
    pub description: String,
    pub project: String,
    pub section: TodoSection,
    pub status: TodoStatus,
    pub version: u64,
    pub done_at: Option<i64>,
    pub due: Option<String>,
    pub labels: Vec<crate::model::Label>,
    pub sessions: Vec<String>,
    /// What it's waiting for or what to review.
    pub note: Option<String>,
    /// Titles of the open todos it depends on.
    pub blocked_by: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TodoSection {
    InProgress,
    Review,
    Ready,
    Waiting,
    Done,
}

/// What you can set. Waiting and review are sections the Mac works out separately.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TodoStatus {
    Todo,
    InProgress,
    Done,
}

// ---- bots (`bot-conversation`, `bot-send`, `bot-answer`, `bot-pause`, `bot-fresh`, `bot-dismiss`, `FeedMsg::bots`) ----

pub use crate::bots::{BotAsk, BotCard, BotChanged, BotConversation, BotEnded, BotEntry, BotEntryKind, BotPast, BotSent, BotStatusLine};

// ---- starting a session (`start-options`, `start`) ----

/// Where a new session runs.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// A new terminal window running the account's command.
    Terminal,
    /// Started without anything coming forward: Claude Code's background service (`--bg`), with
    /// no terminal, where `attach` opens one later; for a harness with no background service of
    /// its own, a terminal opened behind your windows.
    Background,
    /// The Claude app's new-session page, with the folder and prompt filled in.
    ClaudeApp,
    /// A new thread in the Codex app, with the folder and prompt filled in.
    CodexApp,
    /// In Codealong itself, through the account's Agent Client Protocol adapter (acp.rs).
    Codealong,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// What `--model` gets.
    pub id: String,
    pub label: String,
    /// Effort levels this model accepts when narrower than the account's list (Codex's
    /// `models_cache.json` `supported_reasoning_levels`, where only newer models offer `ultra` or
    /// `persistent`). Empty means the account's full effort list applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<String>,
}

impl ModelOption {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), efforts: Vec::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlaceOption {
    pub place: Place,
    /// The app's name, the way buttons say it: Ghostty, Claude app, Codex app.
    pub label: String,
    /// For `Background`: the account's harness has no background service of its own, so the
    /// session starts in a terminal opened behind your windows. False where the Mac runs such a
    /// session in tmux with no tab instead, as Linux does.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub behind: bool,
    /// For `Background`: it goes under the harness's own background service (Claude Code's).
    /// Missing from Macs before 2026-10-23.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub service: bool,
    /// The repos' main checkouts on the device's board that a session started here moves out of
    /// into a worktree of its own before it changes anything (Claude Code's background jobs),
    /// so it can start in one that holds other work without joining it. Missing from Macs
    /// before 2026-11-16, whose sessions start where new work goes as for any other place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolates_in: Vec<String>,
}

/// An account as the new-session sheet offers it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartAccount {
    pub name: String,
    pub harness: Harness,
    /// Where this account can start a session, the usual place first: the one its `start`
    /// setting names, when it has one.
    pub places: Vec<PlaceOption>,
    /// The place its `start` setting names. A start goes there rather than where the last
    /// one went.
    pub chosen: Option<Place>,
    /// Why there's nowhere, when `places` is empty.
    pub unavailable: Option<String>,
    /// The model a session starts on without `--model`: the account's settings.json `model`.
    pub default_model: Option<String>,
    /// The effort level a start without `--effort` resolves to: the account's own `effort`,
    /// else `[harnesses.<harness>] effort`, else the harness's own config (`settings.json`'s
    /// `effortLevel`, `config.toml`'s `model_reasoning_effort`). Missing from Macs before 2026-12-06.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort: Option<String>,
    /// Where `default_effort` comes from: `"account"` (`[[accounts]] effort`), `"harness"`
    /// (`[harnesses.<harness>] effort`), or `"native"` (the harness's own config file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort_from: Option<String>,
    /// Kept for peers of older builds that read `preferred` on `StartAccount`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub preferred: bool,
    /// The models a start on its command line can ask for, as the harness takes them; none when
    /// it takes none, or from a device that lists only Claude Code's (`claude_models`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub models: Vec<ModelOption>,
    /// The effort levels a start on its command line can ask for, lowest first.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<ModelOption>,
    /// Its command line makes a new worktree for a session when asked.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub worktree: bool,
    /// Codealong itself can make a new worktree for a session on this device when the harness or
    /// place doesn't (`worktree.rs`). Missing from Macs before 2026-11-20.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub codealong_worktree: bool,
    /// Of `places`, where one of its sessions that isn't running can go on (`ResumeIn`), in the
    /// same order. Missing from devices before 2026-10-06, which resume one only in a terminal.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub resumes: Vec<Place>,
    /// Its running sessions that Codealong types into can be switched to another of `models`
    /// (`session-model`); those Codealong runs can be, whatever their harness. Missing from Macs
    /// before 2026-10-06.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_model: bool,
    /// Its running sessions that Codealong types into can be switched to another of `efforts`
    /// (`session-effort`); those Codealong runs can be where their agent offers the level.
    /// Missing from Macs before 2026-10-14.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_effort: bool,
    /// Its harness takes those switches typed while a turn runs, for the turn's next step, where
    /// others wait for the turn to end (`session-model`, `session-effort`). Missing from Macs
    /// before 2026-11-10, which switch a session only between turns.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_mid_turn: bool,
    /// Its sessions that go on in its app (`Way::CodexApp`) can be switched to another of
    /// `models` and `efforts` there, running or not, from their next turn (`session-model`,
    /// `session-effort`). Missing from Macs before 2026-10-17.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_in_app: bool,
    /// Where Auto and routing groups pass over this account for one with more room (1 to 100
    /// percent); None is 90%. Missing from Macs before 2026-10-14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_cap: Option<u8>,
    /// The room (percent) below `usage_cap` that Auto and routing groups leave for the sessions
    /// already running on it (`[routing] buffer`); None is 5. Missing from Macs before 2026-10-19.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<u8>,
}

/// A model group from `[[routing.groups]]` that starts and reviews can pick in place of one
/// account.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingGroup {
    pub name: String,
    pub strategy: String,
    pub members: Vec<GroupMember>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupMember {
    pub account: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort level its sessions start at; empty for the account's own. Missing from Macs
    /// before 2026-10-19.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

/// Where a session that isn't running goes on, and on what: a place its account starts sessions
/// in (`StartAccount::resumes`), with the model and effort where that place takes them, as a
/// start's are (`StartSpec`). None of them is the account's own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeIn {
    pub place: Place,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl Default for ResumeIn {
    /// A new terminal, on the account's own model: how a session went on before there was a choice.
    fn default() -> ResumeIn {
        ResumeIn { place: Place::Terminal, model: None, effort: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartOptions {
    /// In config order.
    pub accounts: Vec<StartAccount>,
    /// Folders the Codex app has as projects. A thread started anywhere else adds one.
    pub codex_projects: Vec<String>,
    /// The models a Claude Code start in the terminal can ask for.
    pub claude_models: Vec<ModelOption>,
    /// The effort levels a Claude Code start can ask for, as `--effort` takes them. Missing from
    /// devices that don't know `effort` yet, which start on the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub claude_efforts: Vec<ModelOption>,
    /// Model groups (`[[routing.groups]]` in config.toml) that starts and reviews can pick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<RoutingGroup>,
    /// The group Auto starts from (`[routing] auto`), when one is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auto_group: String,
    /// The group Auto starts from in a project, by the project's name, over `auto_group` there
    /// (`[[projects]] default`). Missing from devices that don't know it, whose Auto goes by
    /// `auto_group` everywhere.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_defaults: std::collections::BTreeMap<String, String>,
}

/// What the sheet asks for.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartSpec {
    pub lane_id: String,
    pub account: String,
    pub place: Place,
    #[serde(default)]
    pub prompt: String,
    /// `--model` for a terminal start; None starts on the account's default.
    #[serde(default)]
    pub model: Option<String>,
    /// `--effort` for a Claude Code start; None starts on the account's own (settings.json's
    /// `effortLevel`, or the model's).
    #[serde(default)]
    pub effort: Option<String>,
    /// A terminal start in a new worktree Claude Code makes (`--worktree`). The apps have
    /// their own worktree choice on their new-session pages.
    #[serde(default)]
    pub worktree: bool,
    /// The todos this session is for, which it's linked to once it starts: one, or several
    /// started together on one prompt. Older windows and commands send one as `todo`.
    #[serde(default, alias = "todo", deserialize_with = "one_or_more")]
    pub todos: Vec<String>,
    /// The session that asked for it, by key: `codealong start` run by an agent. The new session
    /// is marked as started by it (`Session::origin`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// It's a helper of `from` (`codealong start --helper`): it works for that session's agent,
    /// not for you (`Session::helper`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A helper whose `from` is told when its turn ends or it waits on its user
    /// (`codealong start --helper --report`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// Kept apart from your other sessions, as the ones it starts are with it
    /// (`Session::incognito`). What a session in an incognito group starts is in it without
    /// saying so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incognito: bool,
}

/// A list of todo ids, or the one id (or null) that `todo` held.
fn one_or_more<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Ids {
        One(String),
        More(Vec<String>),
    }
    Ok(match Option::<Ids>::deserialize(d)? {
        None => Vec::new(),
        Some(Ids::One(id)) => vec![id],
        Some(Ids::More(ids)) => ids,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The new session's key when Codealong chose its ID, so the board can select it as soon
    /// as it shows.
    pub key: Option<String>,
    /// What to do next, when the app is waiting on you.
    pub message: Option<String>,
}

impl Place {
    pub const ALL: [Place; 5] = [Place::Terminal, Place::Background, Place::ClaudeApp, Place::CodexApp, Place::Codealong];

    /// As config.toml and the command line write it.
    pub fn word(self) -> &'static str {
        match self {
            Place::Terminal => "terminal",
            Place::Background => "background",
            Place::ClaudeApp => "claude-app",
            Place::CodexApp => "codex-app",
            Place::Codealong => "codealong",
        }
    }

    pub fn from_word(w: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.word() == w.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_reads_back_what_it_wrote() {
        let page = Page {
            items: vec![
                Item { at: 1, kind: "you".into(), text: "Fix the build".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: None, input: None, about: None, output: None, output_clipped: false, failed: false, fork_after_turn: false, withdrawn: false, stop: false, blocked: None, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 0, n: 0 },
                Item { at: 2, kind: "tool".into(), text: "Bash · `cargo test`".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: Some("t1".into()), input: Some("cargo test".into()), about: Some("Run the parser's tests".into()), output: Some("ok".into()), output_clipped: true, failed: false, fork_after_turn: false, withdrawn: false, stop: false, blocked: None, questions: vec![Question { question: "Which?".into(), header: None, options: vec![Choice { label: "This".into(), description: None, recommended: false, preview: None }], multi_select: false, form: None }], answers: [("Which?".to_string(), vec!["This".to_string()])].into(), link: Some(Link { url: "https://claude.ai/artifact/Vuaw".into(), title: "Dashboard".into(), note: None }), sent: Some(SentFiles { files: vec!["/Users/me/app/shot.png".into()], caption: Some("Before and after".into()) }), earlier: true, cursor: 120, n: 1 },
                Item { at: 3, kind: "peer".into(), text: "Which test fails?\n\nThe parser's, I think.".into(), from: Some("Review the parser".into()), from_key: Some("claude:work:parser".into()), from_side: None, fyi: true, glance: None, id: None, input: None, about: None, output: None, output_clipped: false, failed: false, fork_after_turn: false, withdrawn: false, stop: false, blocked: None, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 300, n: 0 },
                Item {
                    at: 5,
                    kind: "codealong".into(),
                    text: "About your helpers:\n- “Check staging” (claude:work:k) ended its turn.".into(),
                    from: None,
                    from_key: None,
                    from_side: None, fyi: false,
                    glance: Some(crate::glance::Glance {
                        about: crate::glance::About::Helper,
                        pr: Some(crate::glance::Pr { number: 7, title: "Add teams".into(), url: Some("https://github.com/acme/web/pull/7".into()) }),
                        parts: vec![crate::glance::Part { session: Some(crate::glance::Named { key: "claude:work:k".into(), title: "Check staging".into() }), line: "ended its turn".into(), ..Default::default() }],
                        ..Default::default()
                    }),
                    id: None,
                    input: None,
                    about: None,
                    output: None,
                    output_clipped: false,
                    failed: false,
                    fork_after_turn: false,
                    withdrawn: false,
                    stop: false,
                    blocked: None,
                    questions: Vec::new(),
                    answers: Default::default(),
                    link: None,
                    sent: None,
                    earlier: false,
                    cursor: 380,
                    n: 0,
                },
                Item { at: 4, kind: "note".into(), text: "Stopped from Codealong (your phone)".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: None, input: None, about: None, output: None, output_clipped: false, failed: false, fork_after_turn: false, withdrawn: false, stop: true, blocked: None, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 360, n: 0 },
            ],
            before: Some(0),
            after: 400,
        };
        let back: Page = serde_json::from_value(serde_json::to_value(&page).unwrap()).unwrap();
        assert_eq!(back, page);
        let json = serde_json::to_string(&page).unwrap();
        assert!(json.contains(r#""before":0"#) && !json.contains("\"input\":null") && !json.contains("\"from\":null"), "{json}");
        assert!(json.contains(r#""fromKey":"claude:work:parser""#) && json.contains(r#""about":"helper""#) && !json.contains("\"glance\":null"), "{json}");
        assert!(json.matches(r#""earlier":true"#).count() == 1 && !json.contains(r#""earlier":false"#), "{json}");
        assert_eq!(serde_json::to_value(Answer::Allow).unwrap(), "allow");
    }

    /// Each request's params write what its makers wrote before they were typed, and read what
    /// any device sends, older ones included.
    #[test]
    fn requests_carry_what_they_always_did() {
        use serde_json::json;
        fn v(p: impl Serialize) -> serde_json::Value {
            serde_json::to_value(p).unwrap()
        }
        let key = || "claude:claude:abc".to_string();
        assert_eq!(v(&params::Session::default()), json!({}));
        assert_eq!(v(&params::Session { key: key() }), json!({ "key": "claude:claude:abc" }));
        assert_eq!(v(&params::Page { key: String::new(), before: None }), json!({ "before": null }));
        assert_eq!(v(&params::Page { key: key(), before: Some(120) }), json!({ "key": "claude:claude:abc", "before": 120 }));
        assert_eq!(v(&params::Newer { key: key(), after: 400 }), json!({ "key": "claude:claude:abc", "after": 400 }));
        assert_eq!(v(&params::SentFile { key: key(), cursor: 400, n: 1, file: 2, from: 4096, ..Default::default() }), json!({ "key": "claude:claude:abc", "cursor": 400, "n": 1, "file": 2, "from": 4096 }));
        let clip = params::SentFile { key: key(), cursor: 400, n: 1, file: 2, from: 4096, asset: "cuts/a.mp4".into(), ..Default::default() };
        assert_eq!(v(&clip), json!({ "key": "claude:claude:abc", "cursor": 400, "n": 1, "file": 2, "from": 4096, "asset": "cuts/a.mp4" }));
        let picture = params::SentFile { key: key(), cursor: 400, n: 1, file: u32::MAX, from: 0, path: "/Users/me/shot.png".into(), ..Default::default() };
        assert_eq!(v(&picture), json!({ "key": "claude:claude:abc", "cursor": 400, "n": 1, "file": u32::MAX, "from": 0, "path": "/Users/me/shot.png" }));
        let inside = params::SentFile { entry: "light/hero.png".into(), asked: true, ..picture.clone() };
        assert_eq!(v(&inside), json!({ "key": "claude:claude:abc", "cursor": 400, "n": 1, "file": u32::MAX, "from": 0, "path": "/Users/me/shot.png", "entry": "light/hero.png", "asked": true }));
        // Unsaid, nobody asked: a device from before never has a protected folder read.
        assert!(!serde_json::from_value::<params::SentFile>(v(&picture)).unwrap().asked);
        let at = FileAt { cursor: 400, n: 1, path: "renders/".into(), entry: "hero.png".into(), asset: String::new() };
        assert_eq!(v(&params::FolderList { key: key(), at: at.clone(), asked: false }), json!({ "key": "claude:claude:abc", "at": { "cursor": 400, "n": 1, "path": "renders/", "entry": "hero.png" } }));
        assert_eq!(v(&params::FileStat { key: String::new(), files: vec![at] }), json!({ "files": [{ "cursor": 400, "n": 1, "path": "renders/", "entry": "hero.png" }] }));
        let answer = params::Answer { key: String::new(), id: "t1".into(), answer: Some(Answer::Deny), answers: None, message: None };
        assert_eq!(v(&answer), json!({ "id": "t1", "answer": "deny", "answers": null }));
        let saying = params::Answer { message: Some("Explain it first".into()), ..answer.clone() };
        assert_eq!(v(&saying), json!({ "id": "t1", "answer": "deny", "answers": null, "message": "Explain it first" }));
        let picks = params::Answer { answers: Some(json!({ "Which?": "This" })), answer: Some(Answer::Allow), ..answer };
        assert_eq!(v(&picks), json!({ "id": "t1", "answer": "allow", "answers": { "Which?": "This" } }));
        assert_eq!(v(&params::Send { key: String::new(), text: "hi".into(), now: false, fyi: false, side: String::new(), done_after: false, yours: false }), json!({ "text": "hi", "now": false }));
        assert_eq!(v(&params::Send { text: "hi".into(), fyi: true, ..Default::default() }), json!({ "text": "hi", "now": false, "fyi": true }));
        assert_eq!(v(&params::Send { text: "hi".into(), done_after: true, ..Default::default() }), json!({ "text": "hi", "now": false, "doneAfter": true }));
        // Only a side conversation's copy hands on a secret; a Mac from before reads it as any send.
        assert_eq!(v(&params::Send { text: "hi".into(), side: "5ec7e7".into(), ..Default::default() }), json!({ "text": "hi", "now": false, "side": "5ec7e7" }));
        // Your words passed on to a helper (`session send --yours`); one without it is any send.
        assert_eq!(v(&params::Send { text: "yes".into(), yours: true, ..Default::default() }), json!({ "text": "yes", "now": false, "yours": true }));
        assert!(!serde_json::from_value::<params::Send>(json!({ "text": "yes", "now": false })).unwrap().yours);
        assert_eq!(v(&params::Archive { key: key(), archived: false }), json!({ "key": "claude:claude:abc", "archived": false }));
        assert_eq!(v(&params::Rename { key: String::new(), name: "Fix it".into() }), json!({ "name": "Fix it" }));
        assert_eq!(v(&params::Fork { key: String::new(), prompt: String::new(), side: None, point: None }), json!({ "prompt": "" }));
        assert_eq!(v(&params::Fork { key: String::new(), prompt: "Do it".into(), side: Some("1793-4".into()), point: None }), json!({ "prompt": "Do it", "side": "1793-4" }));
        let at = params::Fork { point: Some(ForkPoint::Through { cursor: 123 }), ..Default::default() };
        assert_eq!(v(&at), json!({ "prompt": "", "point": { "kind": "through", "cursor": 123 } }));
        assert_eq!(serde_json::from_value::<params::Fork>(v(&at)).unwrap(), at);
        assert_eq!(v(&params::Edit { key: key(), cursor: 18342, prompt: "Test it".into() }), json!({ "key": "claude:claude:abc", "cursor": 18342, "prompt": "Test it" }));
        let background = ResumeIn { place: Place::Background, model: Some("opus".into()), effort: None };
        assert_eq!(v(&params::Resume { key: key(), resume: background, prompt: String::new(), done_after: false }), json!({ "key": "claude:claude:abc", "resume": { "place": "background", "model": "opus", "effort": null }, "prompt": "" }));
        assert_eq!(serde_json::from_value::<params::Resume>(json!({ "resume": { "place": "codealong" } })).unwrap().resume, ResumeIn { place: Place::Codealong, model: None, effort: None });
        assert_eq!(v(&params::Model { key: String::new(), model: "haiku".into() }), json!({ "model": "haiku" }));
        assert_eq!(v(&params::Effort { key: String::new(), effort: "high".into() }), json!({ "effort": "high" }));
        // Without a place it goes on in a terminal, as a send to it does.
        assert_eq!(serde_json::from_value::<params::Resume>(json!({ "prompt": "go on" })).unwrap().resume, ResumeIn::default());
        assert_eq!(v(&params::Keys { keys: vec![key()] }), json!({ "keys": ["claude:claude:abc"] }));
        // A window's own question carried no key before a side conversation could be asked from
        // another device.
        assert_eq!(v(&params::Side { key: String::new(), text: "Why a queue?".into(), from: None, seen: false, now: false }), json!({ "text": "Why a queue?" }));
        // A question asked as one is read names it, which a device of a build before leaves alone.
        assert_eq!(v(&params::Side { key: String::new(), text: "And then?".into(), from: Some("7-1".into()), seen: false, now: false }), json!({ "text": "And then?", "from": "7-1" }));
        assert_eq!(v(&params::Side { key: String::new(), text: "Wait".into(), from: None, seen: false, now: true }), json!({ "text": "Wait", "now": true }));
        assert_eq!(v(&params::SideStop { key: key(), from: None }), json!({ "key": "claude:claude:abc" }));
        assert_eq!(v(&params::SideTurnAct { key: key(), id: "t-2".into() }), json!({ "key": "claude:claude:abc", "id": "t-2" }));
        assert_eq!(v(&params::SideForget { key: key(), id: "7-1".into() }), json!({ "key": "claude:claude:abc", "id": "7-1" }));
        assert_eq!(v(&params::Search { words: vec!["webhook".into()], limit: None }), json!({ "words": ["webhook"] }));
        assert_eq!(v(&params::Search { words: vec!["webhook".into()], limit: Some(1000) }), json!({ "words": ["webhook"], "limit": 1000 }));
        assert_eq!(serde_json::from_value::<params::Search>(json!({ "words": ["webhook"] })).unwrap(), params::Search { words: vec!["webhook".into()], limit: None });
        assert_eq!(v(&params::Route { project: "All projects".into(), text: "fix it".into() }), json!({ "project": "All projects", "text": "fix it" }));
        let spec = StartSpec { lane_id: "/r/app".into(), account: "claude".into(), place: Place::Terminal, prompt: String::new(), model: None, effort: None, worktree: false, todos: vec![], from: None, helper: false, report: false, incognito: false };
        assert_eq!(v(&params::Start { spec }), json!({ "spec": { "laneId": "/r/app", "account": "claude", "place": "terminal", "prompt": "", "model": null, "effort": null, "worktree": false, "todos": [] } }));
        let pick = params::StartPick { repo: "acme/app".into(), account: "auto".into(), place: Some(Place::Background), ..Default::default() };
        assert_eq!(v(&pick), json!({ "repo": "acme/app", "account": "auto", "place": "background", "model": null, "effort": null }));
        assert_eq!(serde_json::from_value::<params::StartPick>(json!({ "folder": "~/app", "account": "claude" })).unwrap(), params::StartPick { folder: "~/app".into(), account: "claude".into(), ..Default::default() });
        // What an older device leaves out reads as empty, an archive as one.
        let read = |j: serde_json::Value| (serde_json::from_value::<params::Answer>(j.clone()).unwrap(), serde_json::from_value::<params::Archive>(j).unwrap());
        let (answer, archive) = read(json!({ "key": "claude:claude:abc" }));
        assert_eq!((answer.answer, answer.answers, archive.archived), (None, None, true));
        assert_eq!(serde_json::from_value::<params::Send>(json!({ "key": "k", "text": "hi" })).unwrap().now, false);
        // A bot is named by `bot`, never `key`, which names a session wherever a device reads it.
        assert_eq!(v(&params::BotPage { bot: "b-1".into(), before: None, limit: 120 }), json!({ "bot": "b-1", "limit": 120 }));
        assert_eq!(v(&params::BotPage { bot: "b-1".into(), before: Some(40), limit: 20 }), json!({ "bot": "b-1", "before": 40, "limit": 20 }));
        assert_eq!(serde_json::from_value::<params::BotPage>(json!({ "bot": "security" })).unwrap(), params::BotPage { bot: "security".into(), before: None, limit: 0 });
        assert_eq!(v(&params::BotSend { bot: "b-1".into(), text: "Look at #7".into() }), json!({ "bot": "b-1", "text": "Look at #7" }));
        assert_eq!(v(&params::BotAnswer { bot: "b-1".into(), at: 1_797_000_000_000, text: "Pin v4".into(), ..Default::default() }), json!({ "bot": "b-1", "at": 1_797_000_000_000i64, "text": "Pin v4" }));
        assert_eq!(v(&params::BotPause { bot: "b-1".into(), paused: true }), json!({ "bot": "b-1", "paused": true }));
        assert_eq!(v(&params::BotFresh { bot: "b-1".into() }), json!({ "bot": "b-1" }));
        assert_eq!(v(&params::BotDismiss { bot: "b-1".into(), ask_id: Some("ask-7".into()), at: 7, reason: String::new() }), json!({ "bot": "b-1", "ask_id": "ask-7", "at": 7 }));
        // A Route without `bots`/`standalone` from an older Mac deserializes cleanly, and an older
        // peer (such as a pinned iPhone) ignores additive `bots`/`standalone` fields without seeing
        // any new Action enum variant.
        let legacy_route: Route = serde_json::from_value(json!({
            "action": "start",
            "actions": [["start", 0.9]],
            "sessions": [],
            "noSession": 0.9,
            "lanes": [{"id": "/p/api", "p": 0.9}],
            "repos": [{"id": "Acme/api", "p": 0.9}],
            "ownWorktree": 0.1,
            "duplicate": null,
            "model": "jev",
            "ms": 100,
            "inputTokens": 500
        })).unwrap();
        assert!(legacy_route.bots.is_empty());
        assert_eq!(legacy_route.standalone, 0.0);
        let with_bots = Route { bots: vec![Pick { id: "b-1".into(), p: 0.8 }], standalone: 0.2, ..legacy_route };
        let wire = v(&with_bots);
        assert_eq!(wire["action"], "start");
        assert_eq!(wire["bots"][0]["id"], "b-1");
        assert_eq!(wire["standalone"], 0.2);
    }

    /// The requests about bots read for any linked device, and write only with remote control on:
    /// what's written to one drives its session, as pausing it, starting it afresh and dismissing
    /// its ask do.
    #[test]
    fn a_bots_conversation_is_read_and_writing_to_it_is_control() {
        assert_eq!(reach(BOT_CONVERSATION), Some(Reach::Read));
        assert_eq!(reach(BOT_SEND), Some(Reach::Control));
        assert_eq!(reach(BOT_ANSWER), Some(Reach::Control));
        assert_eq!(reach(BOT_PAUSE), Some(Reach::Control));
        assert_eq!(reach(BOT_FRESH), Some(Reach::Control));
        assert_eq!(reach(BOT_DISMISS), Some(Reach::Control));
        // A session's emblem is how it's shown, but a drawing runs the asked Mac's account.
        assert_eq!(reach(SESSION_EMBLEM), Some(Reach::Organize));
        assert_eq!(reach(SESSION_EMBLEM_DRAW), Some(Reach::Control));
        // Reading a terminal is reading; typing into one, opening one and sizing one are you.
        assert_eq!(reach(SESSION_TERMINALS), Some(Reach::Read));
        assert_eq!(reach(TERMINAL_WATCH), Some(Reach::Read));
        assert_eq!(reach(TERMINAL_INPUT), Some(Reach::Control));
        assert_eq!(reach(TERMINAL_OPEN), Some(Reach::Control));
        assert_eq!(reach(TERMINAL_RESIZE), Some(Reach::Control));
        let mut names: Vec<&str> = REQUESTS.iter().map(|(m, _)| *m).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), REQUESTS.len(), "a request is listed once");
    }

}

// ---- the quick panel: what was said, and where typed text goes ----

/// A session whose text has every word.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub key: String,
    /// The message that matched best, cut to a line around the first match.
    pub snippet: String,
    /// You wrote it; otherwise the agent did.
    pub you: bool,
    pub at: i64,
    /// How well that message matched (the engine's `search::match_score`): higher is better.
    /// Devices of earlier builds don't send it.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub score: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub hits: Vec<Hit>,
    /// Still reading sessions for the first time, so more may match soon.
    pub building: bool,
    /// Searching text is turned off (`days = 0`).
    pub off: bool,
}


// Routing, as the Mac's route.rs reads it from Jev.

/// What Jev thinks you want done with what you typed.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "RouteAction"))]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Send it to a session that's already going.
    Send,
    /// Start a new session with it.
    Start,
    /// It's a search: for a session to open, or, with `no_session` likelier than any session,
    /// for something else a search finds by its words (a PR, an older session).
    Find,
    /// Keep it as a todo.
    Todo,
}

impl Action {
    pub fn key(self) -> &'static str {
        match self {
            Action::Send => "send",
            Action::Start => "start",
            Action::Find => "find",
            Action::Todo => "todo",
        }
    }
    pub const ALL: [Action; 4] = [Action::Send, Action::Start, Action::Find, Action::Todo];
}

/// One option Jev weighed, with its probability.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub id: String,
    pub p: f64,
}

/// A teammate's shared session that may already be doing the work, by the key windows list it by
/// (the engine's sharing/teamlanes.rs), with what a row says of it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeammatePick {
    pub key: String,
    /// The project here their team is in.
    pub project: String,
    pub person: String,
    pub title: String,
    pub repo: String,
    pub branch: Option<String>,
    pub last_activity: i64,
    pub p: f64,
}

/// An account and model Jev suggests starting with (`Route::agents`), with its probability.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentPick {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub p: f64,
}

/// A service the work needs that the device's agents reach through an MCP server or connector
/// (Gmail, Slack, Figma…), with the accounts connected to it (`Route::needs`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NeedPick {
    /// As an account's harness names it.
    pub name: String,
    /// The accounts that can start a session and reach it: the one Auto would pick of them
    /// first, then the rest in config order.
    pub accounts: Vec<String>,
    /// The model Auto would start the first on, where its routing group names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub p: f64,
}

/// A repo's latest starts from the quick panel: how many went into a new worktree, of how many.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Habit {
    pub new: usize,
    pub of: usize,
}

/// The suggestion, with the runners-up, for the panel to show.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub action: Action,
    /// How likely each action is, most likely first.
    pub actions: Vec<(Action, f64)>,
    /// Session keys, most likely first; those Jev gives any real chance, for ranking the search.
    pub sessions: Vec<Pick>,
    /// How likely it is that no listed session is meant.
    pub no_session: f64,
    /// Worktrees (lane ids), most likely first; the top ones only.
    pub lanes: Vec<Pick>,
    /// How likely it is that the work belongs in none of the worktrees: a question about
    /// nothing in them, for a chat in no project. Macs of earlier builds don't send it.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub no_repo: f64,
    /// Repos, the worktrees' probabilities added up: which repo is clearer than which worktree.
    pub repos: Vec<Pick>,
    /// How likely it is that new work wants a worktree of its own: Jev's answer weighed by how
    /// you've started work in the likeliest repo (the engine's starts.rs).
    pub own_worktree: f64,
    /// Jev's answer before that. Macs of earlier builds don't send it.
    #[serde(default)]
    pub own_worktree_asked: f64,
    /// Your latest starts in that repo.
    #[serde(default)]
    pub habit: Habit,
    /// A live session that may already be doing this work, when Jev thinks one is.
    pub duplicate: Option<Pick>,
    /// The same of a teammate's, as far as they share it. Only this device's own panel is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub teammate: Option<TeammatePick>,
    /// The accounts and models Jev suggests starting with, when `[routing] prompt` asks it, most
    /// likely first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentPick>,
    /// The suggested agents for each offered project with its own `routing_prompt` (an empty list
    /// means that project's rules picked `default`, overriding any global `agents`). Macs of
    /// earlier builds don't send it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_agents: std::collections::BTreeMap<String, Vec<AgentPick>>,
    /// The service the work needs, when Jev is sure enough of one and the accounts don't all
    /// reach the same ones: new work starts on an account that reaches it. Macs of earlier builds
    /// don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<NeedPick>,
    /// Bots weighed for coordinating new work (`b-1` locally, `@dev:b-1` on a linked Mac), most
    /// likely first, alongside `standalone`. Macs of earlier builds don't send it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bots: Vec<Pick>,
    /// How likely it is that new work belongs in an independent standalone session rather than
    /// coordinated by one of `bots` (`1.0` when no bots were offered; `0.0` when omitted by older
    /// builds).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub standalone: f64,
    /// The versioned model that answered, such as `jev-1.13.0`.
    pub model: String,
    pub ms: u64,
    pub input_tokens: u64,
}

