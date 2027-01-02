---
paths:
  - "src-tauri/crates/engine/src/tailnet.rs"
  - "src-tauri/crates/engine/src/peers.rs"
  - "src-tauri/crates/engine/src/peers/**"
  - "src-tauri/crates/engine/src/peerfeed.rs"
  - "src-tauri/crates/engine/src/devicekey.rs"
  - "src-tauri/crates/engine/src/remote_terminals.rs"
  - "src-tauri/crates/engine/src/delegation.rs"
  - "src-tauri/crates/engine/src/sharing.rs"
  - "src-tauri/crates/engine/src/sharing/**"
  - "src-tauri/crates/engine/src/bots/home.rs"
  - "src-tauri/crates/engine/src/bots/transfer.rs"
  - "src-tauri/crates/engine/src/actions/linked.rs"
  - "src-tauri/crates/engine/src/actions/files.rs"
  - "src-tauri/crates/engine/src/actions/terminals.rs"
  - "src-tauri/crates/engine/src/farear.rs"
  - "src-tauri/crates/engine/src/todos/sync.rs"
  - "src-tauri/src/screens.rs"
  - "src-tauri/peer/**"
---

# Your other devices

What Tailscale 1.102's command and iroh 1.2 answer and do, as tailnet.rs and codealong-peer's
net.rs use them, and how devices are tested, moved from CLAUDE.md. Paths are under
`src-tauri/`.

- Where the `tailscale` command is, and what `status --json` and `whois --json <ip>` answer:
  `crates/engine/src/tailnet.rs` (`cli`, `parse_status`, `parse_whois`). `whois` answers for this device's
  own address too.
- A TCP listener binds to this device's 100.x address without asking anything. A stream
  accepted from a listener that doesn't block doesn't block either: `peer/src/wire.rs`
  (`Wire::tcp`).
- iroh's endpoint on number 0's relays and address lookup, dialing by key, the connection
  proving both keys, and its own tokio runtime under blocking readers and writers:
  `peer/src/net.rs` (header, `Iroh::start`, `finish`). The public relays are rate-limited:
  real use wants their Pro plan or a self-hosted `iroh-relay`. Address lookup is pkarr and DNS.
  The `EndpointId` is the Ed25519 public key; `PublicKey` prints as hex and parses hex or
  base32, and `fmt_short` is its first five bytes (`peer/src/proto.rs`, `short`). The endpoint
  opens a burst of UDP sockets as the network changes under it: the server went from 35
  descriptors to 116, 81 of them UDP sockets on ports of their own, as the Mac woke on another
  network, and back to 35 within 17 s (2026-11-03, `lsof -p` every 15 s). Under launchd's 256
  that ran the server out of descriptors as a link to a device dropped, hence its higher limit
  (`os::system::more_open_files`).
- A stream from `open_bi` reaches the other side's `accept_bi` only once something is written
  on it.
- Two devices in one process over loopback: `scripts/cargo.sh test peers` (linking, feeds,
  requests and remote control's refusal). By hand, `scripts/cargo.sh test iroh_connects --
  --ignored` connects two iroh endpoints on this device through the relays (it needs the
  internet), and `scripts/cargo.sh test tailnet_here -- --ignored --nocapture` reads this
  device's tailnet and listens on it.
- Sends from another device to real sessions are fine to test, with remote control on.
  `CODEALONG_DEVICE_KEY=<hex>` gives a second copy of the app a device key of its own
  (`crates/engine/src/devicekey.rs`).

## How two devices prove their keys

`peer/src/proto.rs` (`proof_ends`, `proof_message`) has what's signed, `peers/hello.rs` the order.

- Over TCP (`Wire::ends`) a proof names the connection's two ends, address and port, the signer's
  first. Both machines see the same two on a tailnet, since Tailscale changes neither. A program on
  the same Mac has the Mac's address, never the same two ends. Were something between two machines
  to change an address, they'd meet only through iroh, and devices.log would say the proof failed.
- `Linked::tailnet` is no part of it: it's wherever the device last connected from, for its screen.
- iroh's `Wire` has no ends, since iroh proves both keys. The proofs there are the ones every build
  signs, which is all the iPhone app ever gives or takes.
- A build that names the ends says so in its hello's nonce (`hello_nonce`), never only in `knows`:
  the other side signs the nonce, so both act on the same one or the proof fails. Anything else a
  proof comes to depend on has to be settled the same way.
- A build from before (0.69.0 and earlier) is given and asked for the older proof, unless its link
  says it has named the ends (`Linked::names_ends`, kept in devices.json and gone with the link).
- The six digits of an ask to link are `peer/src/digits.rs`'s: both keys and a nonce from each side,
  each fixed by its digest before the other's is seen, the one asked sending its nonce last.
  `peers/digits.rs` has the engine's side, and how many asks show in a while. A build that doesn't say
  `proto::LINK_DIGITS` isn't linked by digits, with no older way to fall back on (asked 2027-01-01).
  Link codes, all the iPhone app links with, are apart from this.
- `peers/hello.rs`'s tests have an older build written out by hand, over loopback.

## A Mac's screen

`src/screens.rs` opens another Mac's screen in Screen Sharing 7.1 (macOS 27.2, read from its code
and tried between two Macs, 2026-12-22):

- It takes `vnc://<host>` links and nothing else: its dictionary has only `GetURL`. A link never
  brings up the session it already has on that host; `openSessionForURL:` compares it with none and
  adds a session. While one is still asking you to sign in, though, a second link added nothing.
- Each session is one TCP connection of the app's own process to port 5900 there, from the moment
  it asks you to sign in, on an IPv6 socket even to an IPv4 address. `sockets_on` finds it.
- The window that asks you to sign in has no title. It keeps connections and passwords by the
  host as the link wrote it, so the link has the MagicDNS name, not the address.
- Asked to come forward with no window open (`open -b`), it shows its Connections window; with one,
  only that.
- `a_real_screen_is_found_and_raised` (screens.rs, by hand) tries the lookup on a real one.

Its address there is the one its last connection over Tailscale came from (`Linked::tailnet`), kept
since iroh often carries the connection between two devices that are both on the tailnet.

## Offline desktop boards

A direct feed can carry a separate signed checkpoint (peer/src/replication.rs). It covers the
desktop view after boundary filtering and a list of reader key hashes. Computers with the
REPLICA capability exchange offers on reconnect or when a source disconnects. Check local
pairings, signature, audience and content before displaying a forwarded copy. Only the direct
feed is a basis for delta resume, automation, authorization or a further offer. The indirect
copy is for windows only. Different READS versions or incompatible serialized fields invalidate a copy. A phone never advertises REPLICA.

## Personal todos

`PERSONAL_TODOS` is a separate capability from the phone's todo list. Exchange only on a
mutually linked desktop connection with the current serial and a subscription in both
directions. Each participant edits and can forward its merged list. The lock and atomic
write on todos.json cover both the portable field versions and the local items. Stable
sync IDs distinguish identical local IDs on different computers. Only portable fields
enter the exchange. An imported todo has no local links to check for protected work, so
`private_copy` also excludes it from project publication. Team todo records and their
project-scoped assignments use the team log independently.

## Linked helpers and desktop bot conversations

`proto::DELEGATION` gates linked helper starts, completion, agent messages and desktop writes
to bots. The receiving machine stamps the short id from the connection. The sending engine
looks up the session and, for a bot, its stable id. `actions/linked.rs` keeps an agent's byline
separate from a desktop user's message. The worker's origin carries a launch id through pending
starts and moves. `delegation.rs` matches it with the receipt the home kept before dispatch,
so reconnecting with a completed turn can report it. The receipt never supplies the contents
of another session's reply. Reports name that session for the parent to read.

The worker never imports the parent's board. `peerfeed.rs` qualifies bot cards and session keys
for windows. An already qualified parent keeps its own prefix. `devices.ts` resolves the address
against both boards and the bot's current session for display only.

`proto::BOT_ARCHIVE` gates archiving idle sessions from a linked bot's ask card (`ArchiveAsk` over
`api::BOT_DESKTOP`, gated on both sides in `actions/linked.rs` `requires` and `peers/answer.rs`,
and `app_only` / `require_window` on the sending window). Boundary bots and boundary sessions stay
on their home machine.

## Messages out of a boundary to another machine

A boundary member's `api::AGENT_MESSAGE` is never forwarded: `actions/linked.rs` `forward` has
letout/there.rs hold it, and a click here or on the phone sends it (`send_let_out`) with `letOut`.
The receiving Mac takes an agent's message into a boundary of its own only with that mark, from a
Mac that says `proto::LET_OUT` (its word that its command never sends the mark: `forward` takes it
out, and peers/answer.rs drops it from any other), or as the answer to a message let out there
(`Replies`). To a session in no boundary it's an agent's message like any, so older Macs take it.

- `api::SESSION_BOUNDARY` is asked as the message is held, and again as its card is read while the
  answer isn't known. Same boundary means same name: config.toml is each machine's own.
- `Peers::ask_sure` tells a request that wasn't done (`NoAnswer::Not`, held again) from one that
  went unanswered (`NoAnswer::Lost`, never held again). A send cut off by the server stopping reads
  as the second as the next one starts (`There::sending`).
- A session's key from another machine starts with `@<short>:`, so `boundary::account_of_key` reads
  its harness as its account. `send.rs` `leaves_boundary` leaves those out for that reason.
- `peers/reach.rs` has the test between two machines; nothing here has run between two real Macs.

## Terminals between Macs

A Mac takes typing into its terminals, opening, sizing, reading and closing them
(actions/terminals.rs `FROM_A_MAC`) from another Mac only when that Mac's hello says
`proto::MAC_TERMINALS` (peers.rs `answer`), which promises its `codealong` command never asks
them: the command is turned down by each request's `command` gate before `device-ask` or
`elsewhere`, and `elsewhere` sends `TYPED` only for `From::Here`. A Mac from before that would
pass on an unknown request from its command, so the gate stays on the receiving side. Running
commands for a session (`api::SESSION_RUN`) and allowing `Run in your terminal` prompts and a
schedule's shell commands (`api::SESSION_ANSWER` with `actions::is_command_allow`) from another Mac's windows follow the
same pattern behind `proto::MAC_RUN` (`DeviceView.runs`), gated in `peers/answer.rs`, `elsewhere`,
`run_is_yours` and `deny_only`; toggling Accept all (`api::SESSION_ACCEPT_ALL`) follows the same
pattern behind `proto::MAC_ACCEPT_ALL`, gated in `peers/answer.rs`, `elsewhere`, `app_only` and
`accept_all_is_its_users`. A call to a session there (`actions/calls.rs` `CALLS`, call/far.rs) goes
behind `proto::MAC_CALLS` by the `byWindow` mark (below): a Mac that doesn't say the word has its call
taken for an agent's and refused. The viewing
Mac keeps which session a remote terminal is under from the last listing (a terminal keeps its id
as it moves to another session there), relays its frames to the windows under `@short:id` and
keeps a whole screen for a second window (remote_terminals.rs). Its windows show the drawer only
for a Mac with remote control on (terminals.ts `theirsShown`): watching alone is a Read there, but
a drawer sizes and focuses what it shows, which that Mac would refuse.

## Reading a boundary's session from another Mac

A boundary keeps its sessions from agents, and a request from another Mac may be an agent's. So
that Mac says when one of its windows asks: `actions.rs` `say_whose` puts `byWindow` in the reads
`windows_read` lists, for `From::Here` alone, and takes it out of anything the command sends
(`command_may_ask` refuses it by hand). `peers/answer.rs` answers a marked read as it answers a
phone's, but only from a Mac whose hello says `proto::MAC_READS`, its word that its command never
sends the mark: a build from before passes on whatever `codealong devices ask` is given. Any other,
from the command or such a build, stays outside every group. `From::Here` is whatever asks as the
windows do, so a process that writes its own `Call` to the socket reads as one, there as on its own
Mac (docs/guide.md *Boundaries*, *What it doesn't do*).
`State::by_window` lets the side conversations and terminal frames that Mac follows go on to it.
The feed is one for the whole Mac, its command included, so it's still veiled, as search and archived
sessions are. A listening with another Mac's ear is held to the boundary as before (farear.rs
`may_show`). Asked 2026-12-23: the boundary needn't hold between your own Macs' windows.

## A conversation's last page, kept while its Mac is away

`peers/kept.rs` keeps the newest page of each conversation a window here showed of another Mac's
(`device-pages/<device short>/<digest>.json` beside config.toml), and `calls.rs` `newest_there` hands
it to a window, never to the command, when the Mac can't be asked.

- What may be kept is the other Mac's to say, with each page: `actions.rs` `MAY_KEEP` is whether one
  asked from outside its boundaries could have it. Without it (a build from before) nothing is
  kept. A later read of its newest page, or of what's new in a session, that says no removes what was
  kept, and only such an answer does: a boundary set up while nobody reads the conversation here leaves
  its page until it's next read, or its session goes. A page further back that says no removes
  nothing, since it can reach into an earlier session whose boundary isn't this one's.
- `prune_pages` runs as a feed is taken in and as a device is unlinked, here or from there. While a
  device is still reading its own sessions (`loading`) what it lists says nothing, so none goes.
- `Inner::kept` is locked before the state and never while the state is held.
- The windows aren't told a page is a kept one: they show whatever is read while the device is away
  as such (`src/away.ts` `awayOf`), and read on from its `after` once it's back.
- `DeviceView::cut_off` says this machine is the one that's cut off, and only where that's sure:
  iroh found no relay, or there's no iroh and Tailscale is missing or stopped, and no device is
  connected. `linked_back` stays true until a new connection has said (`Conn::heard`).

## Listening with another Mac's ear

A session on one Mac listens to a meeting heard by another (`crates/engine/src/farear.rs`,
`peer/types/src/ears.rs`), only between Macs whose hello says `proto::EARS`:

- The Mac you're at lends its ear before it asks (`farear::listen_there`, from `actions::run_as`
  for `api::SESSION_LISTEN` with a remote key): a grant in `lent-ears.json` for the other Mac and
  the session's key there. `SESSION_LISTEN` is `Reach::Control` at the session's Mac, whose
  `answer` stamps `device` from the connection; its listening keeps it as `Listening::ear_on`.
- The session's Mac asks for the ear with `api::EAR_START` (and `EAR_STOP`, `done` once the
  listening ends), stamped the same way. They're `Reach::Read`: the gate is the grant, matched by
  the asking connection's device and the session key, then by listening id once bound. The
  command can't ask them, nor start a listening through the microphone (`listening_is_yours`).
- What the ear hears goes as `Msg::Ears(Ears::Heard)`, one per helper event (ear.rs `Event`,
  serde-tagged), sent straight onto the connection's queue so it stays in order with the `Res`
  to `EAR_STOP`: the last words are through `listen::heard` before `Borrowed::stop` returns. It's
  handled on the reader thread, like `Msg::Terminal`.
- Back the other way go `Ears::Shown` (the `hearing` and `listening-notes` window events, re-keyed
  `@short:` at the ear's Mac) and `Ears::Glance` (the board's glance, None once it stops), which
  the ear's Mac lists under the remote key in its own `Board::listenings`. `api::LISTENING_TAIL`
  reads the tail for a window that starts showing it.
- Losing each other: the lending Mac stops its ear when a send fails; the borrowing Mac sees the
  connection's serial change (`Peers::serial`, `Borrowed::lost`) and waits without counting it
  as a helper dying (`listen::plan`), asking again once `EARS` is known on a new connection. A
  grant left behind (the listening ended while apart) goes after 9 hours, or with Stop.
- `peers::tests::what_one_macs_ear_hears_goes_in_order_to_the_mac_whose_session_listens` covers
  the message between two devices; nothing here has run between two real Macs yet.

## What a bot said, and its files

A device reads a file of another Mac only by where a session named it, which that Mac finds again
in the session's record. A bot's replies, posts and asks are in its own log (`bots/voice.rs`), so
`api::BOT_SAID` as a `FileAt`'s `n` says `cursor` is when the bot said it, and the key names the
bot (`@<short>:bot:<id>`) or any session of its; `actions/bots.rs` `said_at` finds it, behind the
same boundary check as reading the conversation. `proto::BOT_SAID` gates `api::SENT_FILE` alone: a
Mac from before answers a look-up of one (`api::SESSION_FILE_STAT`) with none, as for any path it
doesn't find, so a batch with others in it still goes. The windows say which it is in
`src/ui/BotWords.tsx`. The iPhone app doesn't ask this way yet (2026-12-24).

## Moving a bot

`proto::BOT_HOME` gates a control request stamped by the receiving connection. The UI and
a verified user's terminal ask the local server to initiate a move. The agent request path
cannot issue this message. Linked schedule edits go through the same gate and must still
match a wake's id, bot, revision and shell checks. Linked settings (`Action::Settings`) go
only to a machine advertising `proto::BOT_SETTINGS`, and a read of its notes (`Action::Notes`)
only to one advertising `proto::BOT_NOTES`; an older one is told to update, never
sent a variant it can't parse. `edit_bot` keeps the bot's id, slug, authorship and drawn
picture, refuses a stale `updated_at` and a folder the home's board lacks, and the save runs
through `Op::Save` under the journal lock.

`bots/home.rs` journals one transfer at a time in `bot-moves.json`. Hold its lock before
changing a bot or schedule, including claiming runs. Never hold it across a peer request.
The sender drains jobs, seals a snapshot, then retries that ticket until it gets a durable
receipt. A timeout leaves the old owner frozen. Before sealing, cancellation is local. After
sealing, persist the request and ask the receiver to refuse the ticket under the same lock as
installation. A reserved or installed ticket must finish for the same reason an accepted ticket
cannot be replayed as a new move. The receiving machine reserves the ids and
payload digest before installing anything. It can replay a partial write. A receipt for a
completed install or a refusal survives subsequent moves back. `bots/transfer.rs` keeps
previous sessions relative to their original machines. Preserve a third machine's prefix,
and strip the reader's own when displaying the history or assigning reporting helpers.

## Project members

These are other people. Keep their connections on the separate project keychain entry and
`codealong/project/1` endpoint. Only `peer/src/sharing.rs` messages go over it. No personal
device links, phone privileges or actions. `sharing.rs` cuts a fresh publication from approved
repos on the local board. Its salt, project id and membership live in `project-sharing.json`
through store.rs. The new-team form sends an explicit sessions choice for this computer,
including earlier prompt and reply text. An absent choice from an older client and automatic
enrollment both leave publication off. Keep the Sessions index on the same presence lease,
membership checks and offline snapshots as the project feed. A person filters the index, but
opening a discussion always uses the original project, room, publisher and session id.
`sharing/teamlanes.rs` turns the index into lanes for the windows' Sessions, each tagged
`Lane::teammate`, keyed `team:<room>:<publisher>:<id>`, which no action resolves.
`session_page` and `session_newer` read such a key's turns through `team_caller` and the same
`page`, never through `actions::run`. None of these lanes goes on a board or to a device.
Which PRs a session worked on goes in the feed too (`ProjectFeed::prs`), cut from the board's own
links to the sessions the feed lists and the repos it shares (`Publication::pull_work`), so it shares
no session more. The main window's PRs show them as your other devices' (`TeamLanes::prs`,
boardLists.ts `prSessionsWith`), never as a PR's primary or as an agent of yours at work.
A session's emblem goes in the feed with its title (`SharedSession::emblem`). Its picture is asked
of its publisher by the session's id (`ProjectRequest::Picture`), which reads the picture's name off
its own board, and is kept here as another device's is (`actions::fetched_image`).
A conversation's files go only while `PublishOptions::files` is on too (`Publication::files_of`), and
stay out of the feed. The turns then carry their place in the record, and the page what calls handed
over, by name. A window asks for them as for another device's, by `FileAt`, and
`ProjectRequest::Files` is answered by the same reader (`actions::for_a_teammate`), over
`transcript::shared_at`: never widen that to `cited_at`, which finds every path a reply names. A call's files count only
once it's over and went right (presented.rs `finished`): its result is a line of its own in most
records, so the call alone never says. Never
answer with a path, `asked`, a page's own assets or a record's error. A field added to
the signed feed needs a proof of its own beside the older ones (`activity_hashes` in
`sharing/history.rs`): a replica that can't read the field drops it before it checks the signature.

The `sessions team` command uses `team_session_index`, the agent-readable summary
of published session rows. Never add a session action key to a teammate summary.
Its `id` (`teammate:<hash>`) tells rows apart between two looks of `codealong changes`, and a bot
names a session by it in what a post is about. Only a window can ask which session it is
(`team_named`), to show it or to start a message its user sends.
The quick panel's decision model is asked about teammates' sessions apart from your own
(route.rs `teammate_question`), for this computer's panel alone, never a phone's or a command's.
`PublishOptions::titles_only` lists sessions `share_session` turns down for whose they are (a
bot's work, a boundary's account). They have no conversation and no parent, and a todo
linked to one isn't published.
`sharing/overlaps.rs` says which are plainly the same work as a session here, for `changes` and an
orchestrator's watch. Keep it to what both name: anything looser is the bot's to weigh.
Keep the full index, transcripts, rooms and general team changes behind `team_caller`.
The narrow exceptions for sending are three. `team_session_link` (`sharing/network/links.rs`).
It requires the team's local `agentLinks` permission. The agent and target must both
be in this computer's current publication. Only queue the fixed DM and its native
session link after rechecking the preview against the session, permissions, person
and their exact admitted computers. Never accept caller-supplied message text here.
`team_ask` (`sharing/network/requests.rs`) does take an agent's words, under a permission of its
own (`agentAsks`, which `agentLinks` never implies): one short question to one person about one PR
in a published repo, from a session that has worked only in that project and is outside every
boundary. It's a direct message whose anchor is `codealong.ask/1/<asker>/<bot name>` and
whose body says an agent asks, for builds that don't know the anchor. The receiver treats it as
words to show: it starts no review and is sent to no session or bot, but the one its user set to
draft their replies (`Bot::drafts_replies`, `sharing/network/drafts.rs`), as an agent's words to
weigh. That bot's `team_ask_draft` keeps text on this computer and posts nothing. Only
`team_ask_reply`, a click in Codealong's own window (`app_only`), posts it on GitHub, in the words
that window showed. A held question never waits past ten minutes. Its caps hold on the
receiving side too, whatever the sender's build allows. `team_asks_done` is the person's alone.
The third is `team_bot_reply` (`sharing/network/botasks.rs`): a bot its user lets the team
ask (`Bot::team`) answers an ask with its own text, but only from
its session now, only the bot that was asked, and only into the thread that asked it (an
anchor `codealong.bot/1/<team id>/<name>` marks the post as the bot's). Its bots go in this
computer's presence (`TeamPresence::bots`), not in the signed activity feed, so an older
`cap2` replica still verifies the feed; what another computer says there is cut to its shape
(`botasks::tidy`). What it chose to share goes there too (`TeamPresence::shares`, `Room::presence`),
for Members: what the choices come to, never `agentLinks` or `agentAsks`, which are between a person
and their agents. An answer never asks a bot, and only channels and direct messages with
this computer ask one: never a session's or PR's discussion.

Only the creator orders posts in original `cap1` teams. They require a
live host for membership refresh. Opt-in `cap2` teams exchange signed public data between
members (`sharing/history.rs` and `sharing/network/mesh.rs`). Enroll needs the creator.
Apply its signed membership first. Each grant has a fresh hash chain, and a closed grant
only keeps the prefix the creator saw. Each publisher owns its latest activity revision.
Only direct presence is live. No team grants a personal device access. Direct messages
and conversation pages always go between the two members themselves. The opt-in peer test `project_and_personal_connections_are_distinct` exercises the
protocol split with real iroh endpoints. The opt-in engine test
`project_guests_without_creator` exercises public posts and direct messages over two
temporary iroh endpoints with the host offline. A departure signs an empty feed, retries
across restarts and names the grant so it cannot close a later admission.

Project identity links in `sharing/identity.rs` group display names only. Never substitute a
person id for the authenticated device on session reads, permissions or DM delivery. Each
device signs its own latest declaration for the room and admission. A link needs both the
request and the primary's signature over its exact digest. The code stays local on the two
machines. A dismissal covers only that request. Hosted rooms assign admission ids and accept
only the caller's own declaration in Sync. Offline rooms use the grant stream and advertise
per-device revisions in Heads. Exchange profiles only under the same signed policy with a
peer advertising identity support. New grants and role changes retire old streams.

Shared team todos (sharing/tasks.rs) are a projection of channel posts, independent of
published read-only personal todo summaries. An anchor on #general carries the operation,
so older members can read its text and forward the unchanged signed record. A reply
references the previous edit of the same field or its creation. Never use message arrival
order or clocks to resolve concurrent edits. Unverified assignment tokens hash the room,
primary project key and admission. A signed directory (sharing/people.rs) binds those
tokens to a project-scoped person key. Resolve on read, never rewrite a signed log.
Only a continuous role change may carry an existing proof onto a new grant. Rejoining
needs a fresh proof. A name or a UUID never suffices. Sync and Heads advertise the
directory version. Only send claims to a capable creator, and only witness a claim
on that device's authenticated connection. Relay the signed directory, never the
recovery seed or global person ID. Independent membership still controls every read.
A private group send pins the admissions and uses separate direct deliveries with
one display id. Acknowledging one must never clear a second recipient’s outbox entry.

The local person pin (person.json) stores a UUID, signing generation and whether an
identity has been used. The local seed lives in OS credential storage. Never send it to
an automatically linked computer or in a project feed. Explicit transfer uses a
one-use ephemeral key, recovery accepts a checksummed code. Apple Passwords backup is manual. These builds
lack an authorized data protection keychain access group (Apple TN3137). Exercise these with made-up keys in
tests. A person-restricted invitation proves possession of the existing project key
over the fresh invitation and exact joining endpoint, then still requires admission.

The optional 1Password backup (sharing/account/vault.rs) uses CLI 2.30+ with desktop
integration. Check the version before writing because older releases lack --reveal.
Pass the Login template on stdin. With no --vault, item create uses
the selected account’s built-in private vault (op item create --help). Pin its
user UUID, never pick an account by email or a vault by name. Filter item list
by tag and check the vault type before fetching a secret. Never surface CLI output
or parse errors in the window. Test with procs::stand_in, never a real vault.

With Include my linked computers, only mutual direct desktop links advertising REPLICA
and TEAM_LINK exchange ComputerLink offers and claims. Never relay one as a checkpoint.
The local project must be configured under the same name and free of another team.
Only a project key signs a claim. The host accepts a versioned computer list over the
original member’s authenticated project connection, tied to the current admission, only
for the host or an explicitly approved sponsor. A normal Join with no list keeps its
original meaning. An older host cannot acknowledge a computer list. The signed policy
format stays unchanged. Desktop names and personal keys stay out of that policy, feeds
and messages. The new desktop enrolls on its own project connection with publication off.
Both project keys still sign the existing identity link, with the code carried by the
personal connection. The owner’s settings and DMs are never copied.
