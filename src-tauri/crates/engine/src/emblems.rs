//! Session emblems (`[emblems]`): something you can name beside each session's title, an emoji
//! or a small picture, so the sessions beside each other read apart at a glance and one is
//! remembered as "the dinosaur".
//!
//! - `kind = "emoji"`: Jev picks the emoji that stands for what the session works on, from
//!   `EMOJI`, by its title and first prompt (or its latest, where its harness keeps only that).
//!   Its answer ranks them, and the session gets the likeliest that no other current session of
//!   its project shows, among those nearly as likely as the first (`pick_emoji`).
//! - `kind = "drawn"`: an account that draws (`Adapter::draw`, Codex's image tool) draws one
//!   thing it picks for what the session works on, told what the sessions beside it show so it
//!   picks something else, and drawn as `[emblems] prompt` says (`draw_prompt`). The picture is
//!   cut to the thing, a plain white background made clear, and kept small (`shrink`) as a kept
//!   image, which the windows load and other devices ask for: `PICTURE_PX` a side, or for a bot's
//!   face, which shows bigger, `FACE_PX` (`side_of`). One at a time: each takes a minute or so and
//!   an image turn of the account's usage.
//!
//! What a session is given is kept for its life (emblems.json), whatever its title becomes, and
//! the newest sessions are given theirs first. A helper shows the emblem of the session it works
//! for and gets none of its own. The engine asks (`engine/emblems.rs` `look_emblems`, `draw_emblem`);
//! `Store::emblem_of` is what each session shows.
//!
//! A bot (bots/mod.rs) has a face its sessions and their helpers show in place of emblems of their
//! own: the emoji you gave it, or, where you asked for one (`Bot::drawn`), a picture drawn from its
//! name and standing prompt, or from the words it was last drawn as (`Bot::drawn_as`), kept under
//! `bot_key`. It's drawn whatever kind `[emblems]` has on, before any schedule's or session's, and
//! again when you ask for another (`Store::bots`).
//!
//! A session can be given one by hand (`codealong session emblem`, `Kept::given`): any emoji, a
//! picture from a file (`given_picture`, made small as a drawn one is), or one drawn now from words
//! said with it (`draw_by_hand`). That one shows whatever kind `[emblems]` has on, and with emblems
//! off, and nothing picked, drawn or taken from a schedule after replaces it until it's put back
//! (`Store::give`). A helper given one shows its own rather than its session's.
//!
//! A schedule that starts sessions has one emblem, picked as a session's is from its name and
//! prompt and kept under `schedule_key`, which each of its sessions takes (`Store::inherit`) in
//! place of one of its own: its runs read as one thing, and a schedule that starts a session a
//! day costs one question or one drawing, not one for each run. One your machines share has one
//! emblem on all of them (`Store::heard`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::config::{AccountCfg, EmblemKind};
use crate::jev;
use crate::model::{Board, Emblem, Session};
use crate::schedules::Schedule;
use crate::util::DAY_MS;

/// The emoji Jev picks from: a name, the emoji, and what it stands for, which is what Jev reads.
/// Each is a thing you can name at a glance; what it stands for leans on what coding sessions
/// work on, and on a pun where one is handy (a spool for threads, a dinosaur for Rex). Jev takes
/// at most 255 options.
pub const EMOJI: &[(&str, &str, &str)] = &[
    ("bug", "🐛", "A bug: something broken, a crash, an error, a regression."),
    ("ladybug", "🐞", "A small bug: a glitch, a cosmetic problem, a nit, a flaky test."),
    ("fire", "🔥", "Something urgent: an outage, a hotfix, an incident in production."),
    ("ambulance", "🚑", "Recovering from a disaster: a rollback, restoring lost data, a post-mortem."),
    ("test-tube", "🧪", "Tests: writing or running them, coverage, a test harness, checks."),
    ("microscope", "🔬", "Looking closely: debugging one path, tracing why something happens."),
    ("magnifier", "🔍", "Search: a search feature, finding things, indexing, lookups."),
    ("detective", "🕵️", "An investigation: hunting down a cause, gathering evidence, auditing."),
    ("compass", "🧭", "Exploring: finding your way around a codebase, research, navigation."),
    ("map", "🗺️", "Maps: locations, geography, routes between places, a site map."),
    ("palette", "🎨", "Visual design: colors, styles, CSS, themes, how something looks."),
    ("paintbrush", "🖌️", "Painting the screen: rendering, repainting, drawing, fills."),
    ("crayon", "🖍️", "Sketching: a canvas, drawing tools, doodles, mockups."),
    ("frame", "🖼️", "Images: photos, icons, image processing, thumbnails."),
    ("camera", "📸", "Screenshots: capturing the screen, snapshots, photos taken."),
    ("movie", "🎬", "Video and motion: animation, recordings, transitions."),
    ("music", "🎵", "Music and audio playback."),
    ("microphone", "🎤", "Voice: speech input, dictation, recording audio, a talk."),
    ("speaker", "🔊", "Sounds: sound effects, alerts that play, volume."),
    ("bell", "🔔", "Notifications: alerts, badges, reminders."),
    ("envelope", "✉️", "Email: sending mail, newsletters, mail templates."),
    ("mailbox", "📬", "An inbox: messages arriving, incoming mail, a queue of things to read."),
    ("speech", "💬", "Chat: conversations, messages, replies, transcripts."),
    ("thought", "💭", "Thinking: an agent's reasoning, ideas being weighed."),
    ("megaphone", "📣", "Announcing: marketing, a launch post, broadcasting to many."),
    ("newspaper", "📰", "News: a changelog, release notes, a blog post."),
    ("book", "📖", "Documentation: a guide, a README, explaining how something works."),
    ("books", "📚", "A library of documents: a knowledge base, references, a wiki."),
    ("memo", "📝", "Notes and drafts: writing prose, a letter, a report."),
    ("pencil", "✏️", "Editing words: wording, copy changes, renaming."),
    ("clipboard", "📋", "Copy and paste, the clipboard, forms to fill in."),
    ("checkmark", "✅", "Tasks: todos, checklists, marking things done, triage."),
    ("calendar", "📅", "Dates: calendars, events, schedules, planning."),
    ("alarm-clock", "⏰", "Alarms: timers, snoozing, reminders at a time, waking up later."),
    ("hourglass", "⏳", "Waiting: slowness, long-running work, progress bars, delays."),
    ("stopwatch", "⏱️", "Timing: benchmarks, measuring how long something takes."),
    ("zap", "⚡", "Speed: performance, latency, making something faster."),
    ("rocket", "🚀", "Shipping: a release, a deploy, launching, publishing a version."),
    ("package", "📦", "Packaging: dependencies, upgrades, npm, cargo, bundles, installers."),
    ("gift", "🎁", "A new feature as a present: a surprise, a welcome, onboarding."),
    ("toolbox", "🧰", "A kit of tools: utilities, an SDK, developer tooling."),
    ("hammer-wrench", "🛠️", "The dev setup: build scripts, CI, linting, configuration."),
    ("wrench", "🔧", "A small fix or adjustment: tuning, maintenance, tweaks."),
    ("hammer", "🔨", "Building: compiling, builds that break, construction."),
    ("nut-bolt", "🔩", "Nuts and bolts: low-level internals, fastening parts together."),
    ("gear", "⚙️", "Settings: preferences, options, configuration files."),
    ("robot", "🤖", "Agents and bots: automation, agents working on their own."),
    ("sparkles", "✨", "AI and polish: models, prompts, making something shine."),
    ("brain", "🧠", "Memory and reasoning: what an agent remembers, learning, intelligence."),
    ("crystal-ball", "🔮", "Predictions: suggestions, forecasts, guessing what's next."),
    ("dice", "🎲", "Chance: randomness, probabilities, sampling, shuffling."),
    ("puzzle", "🧩", "Add-ons: plugins, skills, extensions, pieces that fit together."),
    ("plug", "🔌", "Integrations: connecting another service, connectors, MCP servers."),
    ("link", "🔗", "Links: URLs, deep links, linking things together."),
    ("chain", "⛓️", "Chains: pipelines, steps that depend on each other."),
    ("hook", "🪝", "Hooks: git hooks, webhooks, React hooks, lifecycle hooks."),
    ("key", "🔑", "Sign-in: authentication, logins, tokens, API keys, the keychain."),
    ("old-key", "🗝️", "Secrets: old credentials, unlocking something long locked."),
    ("lock", "🔒", "Privacy and encryption: locking things down, permissions."),
    ("shield", "🛡️", "Security: vulnerabilities, sandboxing, protection, security reviews."),
    ("passport", "🛂", "Approvals: permission prompts, checks before something is allowed."),
    ("siren", "🚨", "Alarms: monitoring alerts, something flagged as wrong."),
    ("stop-sign", "🛑", "Stopping: cancelling, aborting, interrupting a turn, stop logs."),
    ("no-entry", "⛔", "Blocked: access denied, rejected calls, forbidden actions."),
    ("construction", "🚧", "Work in progress: a migration under way, something half-built."),
    ("traffic-light", "🚦", "Flow control: rate limiting, statuses, go and wait."),
    ("thermometer", "🌡️", "Health checks: metrics running hot, load, temperature."),
    ("chart-up", "📈", "Growth: analytics, usage going up, dashboards."),
    ("chart-down", "📉", "Falling numbers: costs or metrics going down, a drop."),
    ("bar-chart", "📊", "Data: statistics, reports, evaluations, numbers in charts."),
    ("abacus", "🧮", "Counting: calculations, math, totals, tokens counted."),
    ("money-bag", "💰", "Money: pricing, costs, billing, budgets."),
    ("credit-card", "💳", "Payments: checkout, cards, subscriptions."),
    ("receipt", "🧾", "Receipts: invoices, accounting, a record of what was spent."),
    ("cart", "🛒", "Shopping: a store, products, orders, a marketplace."),
    ("bank", "🏦", "Finance: banking, accounts and balances."),
    ("scales", "⚖️", "Weighing: comparing options, trade-offs, legal matters, licenses."),
    ("briefcase", "💼", "Business: a client, a job, professional matters, hiring."),
    ("handshake", "🤝", "Agreements: collaboration, partnerships, handing work over."),
    ("people", "👥", "People: users, teams, profiles, sharing, roles."),
    ("family", "👪", "Parents and children: lineage, child sessions, inheritance."),
    ("baby", "👶", "Something brand new: a first version, bootstrapping a project."),
    ("hatching", "🐣", "Hatching: something just born, a first run, an MVP."),
    ("egg", "🥚", "Beginnings: chicken-and-egg problems, setup before setup."),
    ("tree", "🌳", "Trees: hierarchies, file trees, a tree view."),
    ("seedling", "🌱", "Starting small: scaffolding, seeding data, growing something."),
    ("cactus", "🌵", "Something prickly: touchy code, a thorny problem."),
    ("mushroom", "🍄", "Spreading: things that multiply, growth in the dark, power-ups."),
    ("leaf", "🍂", "Falling away: deprecations, sunsetting, removing what's old."),
    ("sunflower", "🌻", "Cheer: brightness, light themes, a friendly touch."),
    ("rose", "🌹", "Something pretty: a polished design, a gift for someone."),
    ("bouquet", "💐", "A bunch of things: many changes gathered, a collection."),
    ("broom", "🧹", "Cleanup: refactoring, tidying, removing clutter, simplifying."),
    ("recycle", "♻️", "Reuse: caching, reusing worktrees, retries, recycling."),
    ("wastebasket", "🗑️", "Deleting: removal, garbage collection, archiving old things."),
    ("scissors", "✂️", "Cutting: trimming, splitting, cropping, removing parts."),
    ("sponge", "🧽", "Scrubbing: sanitizing data, soaking up input, cleaning."),
    ("spool", "🧵", "Threads: conversation threads, threading, concurrency, weaving things in."),
    ("yarn", "🧶", "Tangles: untangling messy code, knitting pieces together."),
    ("knot", "🪢", "A knot: deadlocks, tied-up dependencies, a hard problem."),
    ("t-rex", "🦖", "Something old or big and fierce: legacy code; anything called Rex."),
    ("sauropod", "🦕", "Something huge and slow-moving: big files, monoliths, big migrations."),
    ("dragon", "🐉", "A dragon to slay: a big hairy problem, a legendary bug."),
    ("unicorn", "🦄", "Something rare: an edge case, magic, an unlikely idea."),
    ("snail", "🐌", "Slowness: a slow build, a slow page, latency that crawls."),
    ("turtle", "🐢", "Steady pacing: backoff, throttling, patience."),
    ("rabbit", "🐇", "Quick hops: speedups, quick fixes, going down a rabbit hole."),
    ("octopus", "🐙", "GitHub: issues, pull requests, Actions, the gh command."),
    ("snake", "🐍", "Python: Python scripts and packages."),
    ("crab", "🦀", "Rust: Rust code, cargo, crates."),
    ("elephant", "🐘", "Big memory: Postgres, large databases, remembering a lot, PHP."),
    ("whale", "🐳", "Containers: Docker, images, Kubernetes."),
    ("penguin", "🐧", "Linux: running on Linux, distributions, its desktops."),
    ("apple", "🍎", "Apple's platforms: macOS, iOS, Swift, Xcode."),
    ("phone", "📱", "A phone app: iPhone, Android, mobile layouts."),
    ("laptop", "💻", "A laptop app: native windows, the Mac, its notch, the menu bar."),
    ("desktop", "🖥️", "Big screens: displays, monitors, where windows go."),
    ("keyboard", "⌨️", "The keyboard: shortcuts, key handling, typing, focus."),
    ("mouse", "🖱️", "The pointer: clicks, hover, drag and drop."),
    ("joystick", "🕹️", "Controls: input devices, steering, game controls."),
    ("game", "🎮", "Games: game logic, gamepads, playful features."),
    ("globe", "🌍", "The web: websites, the browser, the world, languages."),
    ("satellite", "📡", "Remote connections: syncing between devices, signals, polling."),
    ("antenna", "📶", "Connectivity: being online or offline, Wi-Fi, signal strength."),
    ("cloud", "☁️", "The cloud: hosting, workers, buckets, DNS, servers somewhere else."),
    ("storm", "⛈️", "A storm: many failures at once, flaky infrastructure, chaos."),
    ("sun", "☀️", "Light: light mode, mornings, a fresh start, daily jobs."),
    ("moon", "🌙", "Night: dark mode, sleeping, idle states, overnight jobs."),
    ("star", "⭐", "Favorites: stars, ratings, pins, highlights."),
    ("rainbow", "🌈", "Many colors: color palettes, gradients, variety."),
    ("snowflake", "❄️", "Freezing: frozen windows, hangs, cold starts, a code freeze."),
    ("ice", "🧊", "Cold storage: caches, frozen data, cooling down."),
    ("droplet", "💧", "Leaks: memory leaks, draining, something dripping away."),
    ("wave", "🌊", "Streams: streaming data, floods of events, waves of requests."),
    ("volcano", "🌋", "Eruptions: crashes that blow up, panics, overflows."),
    ("comet", "☄️", "Something fleeting: one-off runs, spikes, transient errors."),
    ("mountain", "⛰️", "A big climb: a large project, a hard milestone, peak load."),
    ("island", "🏝️", "Isolation: sandboxes, isolated worktrees, offline mode, time off."),
    ("house", "🏠", "Home: the home screen, home life, the household."),
    ("office", "🏢", "Organizations: companies, workspaces, enterprise, teams."),
    ("factory", "🏭", "Production: generators, making things at scale."),
    ("bridge", "🌉", "Bridges: adapters, interop, gateways between systems."),
    ("door", "🚪", "Doors: entry points, sign-in screens, openings and exits."),
    ("window", "🪟", "Windows: app windows, panels, Microsoft Windows."),
    ("mirror", "🪞", "Mirrors: reflections, replicas, previews, mirrored state."),
    ("ladder", "🪜", "Step by step: escalation, levels, incremental work."),
    ("school", "🏫", "Learning: tutorials, teaching, explaining a concept."),
    ("graduation", "🎓", "Mastery: onboarding done, skills learned, certification."),
    ("trophy", "🏆", "Winning: achievements, scores, goals reached, leaderboards."),
    ("medal", "🥇", "Ranking: sorting, order, priorities, first place."),
    ("target", "🎯", "Aiming: goals, accuracy, precision, targeting."),
    ("red-flag", "🚩", "Flags: feature flags, red flags, markers to look at."),
    ("finish-flag", "🏁", "Finishing: wrapping up, landing work, the end of a race."),
    ("pushpin", "📌", "Pinning: pinned items, keeping something in place."),
    ("bookmark", "🔖", "Bookmarks: saved views, saved places, marks to come back to."),
    ("label", "🏷️", "Labels: tags, names, attribution, versions, prices."),
    ("paperclip", "📎", "Attachments: attached files, uploads, clipping things together."),
    ("folder", "📁", "Folders: files, paths, directories, organizing."),
    ("cabinet", "🗄️", "Storage: archives, records kept, file storage."),
    ("floppy", "💾", "Saving: persistence, saved state, backups."),
    ("card-index", "🗃️", "Databases: tables, schemas, migrations, queries, SQL."),
    ("scroll", "📜", "Logs and history: log files, long records, scripts."),
    ("page", "📄", "Documents and formats: PDFs, parsing, importing, exporting files."),
    ("inbox-tray", "📥", "Importing: downloads, ingest, incoming data."),
    ("outbox-tray", "📤", "Exporting: uploads, sending out, publishing data."),
    ("refresh", "🔄", "Refreshing: reloads, syncing, loops that come back around."),
    ("repeat", "🔁", "Repeating: recurring schedules, cron jobs, loops, retries."),
    ("shuffle", "🔀", "Branching and merging: git branches, rebases, reordering."),
    ("anchor", "⚓", "Anchors: fixed positions, docking, anchors in a page, stability."),
    ("ship", "🚢", "A big crossing: a major release, a large move, a fleet."),
    ("airplane", "✈️", "Travel and moving: moving between machines, migrations, trips."),
    ("car", "🚗", "Driving: drivers, getting from place to place, a quick trip."),
    ("train", "🚆", "Trains: release trains, queues in order, things on a timetable."),
    ("bicycle", "🚲", "Something light: a minimal version, a lightweight approach."),
    ("fuel", "⛽", "Limits: usage limits, quotas, running out, credits."),
    ("battery", "🔋", "Power: battery life, energy use, resources left."),
    ("light-bulb", "💡", "Ideas: brainstorming, a proposal, a spec, product thinking."),
    ("flashlight", "🔦", "Finding hidden things: highlighting, spotlighting, discovery."),
    ("telescope", "🔭", "Looking far: long-term plans, roadmaps, distant systems."),
    ("magnet", "🧲", "Pulling in: fetching, snapping into place, sticky things."),
    ("dna", "🧬", "Structure: schemas, types, what makes something itself."),
    ("atom", "⚛️", "React: components, state, atoms of a UI."),
    ("pill", "💊", "Remedies: patches, small cures, a quick fix that works."),
    ("syringe", "💉", "Injection: dependency injection, injected scripts, inserted content."),
    ("stethoscope", "🩺", "Diagnosis: a doctor command, figuring out what's wrong."),
    ("bandage", "🩹", "A patch: a workaround, healing a small break."),
    ("microbe", "🦠", "Contagion: malware, viruses, problems that spread."),
    ("bomb", "💣", "Something explosive: a risky change, a crash that takes everything down."),
    ("boom", "💥", "Collisions: conflicts, merge conflicts, crashes."),
    ("ghost", "👻", "Something missing: invisible UI, things not showing, hidden state."),
    ("alien", "👽", "Something foreign: third-party code, an unfamiliar codebase, odd behavior."),
    ("skull", "💀", "Dead things: dead code, killed processes."),
    ("zombie", "🧟", "Zombies: orphaned processes, stale sessions that won't die."),
    ("mask", "🎭", "Roles: modes, personas, switching between modes."),
    ("eyes", "👀", "Watching: monitoring, observing, reviewing, looking over work."),
    ("ear", "👂", "Listening: event listeners, feedback, hearing back."),
    ("raised-hand", "✋", "Holding on: pausing, waiting for permission, asking to wait."),
    ("waving-hand", "👋", "Greetings: welcome screens, hellos and goodbyes, onboarding."),
    ("thumbs-up", "👍", "Approval: approving, sign-off, reactions, likes."),
    ("muscle", "💪", "Strength: robustness, hardening, resilience."),
    ("party", "🎉", "Celebrating: a launch, completion, delight."),
    ("balloon", "🎈", "Something playful: an easter egg, a light touch."),
    ("smile", "😊", "Something friendly: a small delight, a casual chat."),
    ("thinking", "🤔", "Open questions: figuring out what to do, uncertainty."),
    ("question", "❓", "Questions: asking you something, help, FAQs."),
    ("warning", "⚠️", "Warnings: lint warnings, deprecations, caution."),
    ("hundred", "💯", "Completeness: full coverage, perfect scores, 100%."),
    ("new", "🆕", "Something new: new features, new versions, fresh starts."),
    ("up", "🆙", "Upgrades: version bumps, updates, raising levels."),
    ("zzz", "💤", "Sleep: snoozing, idle, sleeping processes, delays until later."),
    ("dizzy", "💫", "Spinning: spinners, loading states, confusion, rotation."),
    ("dash", "💨", "Rushing: running fast, quitting, exits."),
    ("hole", "🕳️", "Holes: gaps, missing data, rabbit holes."),
    ("infinity", "♾️", "Endless: infinite loops, infinite scroll, things that run forever."),
    ("crown", "👑", "The main one: the primary, root, admins, leaders."),
    ("gem", "💎", "Quality and Ruby: Ruby gems, polish, something precious."),
    ("coffee", "☕", "Coffee: Java, long sessions, a break while waiting."),
    ("pizza", "🍕", "Slices: splitting work into pieces, sharing out."),
    ("cookie", "🍪", "Cookies: browser cookies, sessions on the web, consent."),
    ("cake", "🎂", "Layers: layered architecture, birthdays, anniversaries."),
    ("pepper", "🌶️", "Spicy: hard or risky work, heat, intensity."),
    ("salt", "🧂", "Salt: hashing, cryptography, a pinch of something."),
    ("honey", "🍯", "Honey: honeypots, sweet spots, sticky state."),
    ("bee", "🐝", "Busy workers: a hive of jobs, many small tasks."),
    ("ant", "🐜", "Tiny workers: background workers, many small processes."),
    ("spider", "🕷️", "Crawling: web scraping, crawlers, spidering links."),
    ("web", "🕸️", "Webs: graphs, networks of dependencies, tangled links."),
    ("owl", "🦉", "Night owls and wisdom: late-night jobs, insight."),
    ("parrot", "🦜", "Repeating: echoes, mimicking, copied output, duplicates."),
    ("fox", "🦊", "Cleverness: a clever trick, browsers, Firefox."),
    ("cat", "🐱", "Cats: concatenation, curiosity, small pets."),
    ("dog", "🐶", "Watchdogs: guarding, fetching, loyal background jobs."),
    ("bird", "🐦", "Small messages: posts, tweets, notes that fly out."),
    ("butterfly", "🦋", "Transformation: rewrites, migrations, the butterfly effect."),
    ("frog", "🐸", "Leaps: jumping between screens, hopping from step to step."),
    ("shark", "🦈", "Lurking danger: threats, attackers, aggressive bots."),
    ("fish", "🐟", "Fishing: phishing, catching things, the fish shell."),
    ("shell", "🐚", "The shell: shell scripts, the command line, terminals."),
    ("paws", "🐾", "Tracks: tracing footsteps, telemetry, following a trail."),
    ("horse", "🐎", "Workhorses: reliable jobs, horsepower, racing."),
    ("lion", "🦁", "Bold moves: big decisions, brave changes, leadership."),
    ("ufo", "🛸", "The unexplained: mysterious behavior, unknown causes."),
    ("telephone", "☎️", "Calls: RPC, calling functions, phoning someone."),
    ("pager", "📟", "Paging: on-call, pagination, pages of results."),
    ("printer", "🖨️", "Printing: print layouts, output devices, printed reports."),
    ("tv", "📺", "Screens to watch: streaming video, dashboards on a wall."),
    ("radio", "📻", "Broadcasts: pub/sub, signals sent to many listeners."),
    ("watch", "⌚", "Wearables: watches, watchOS, keeping time."),
    ("ruler", "📏", "Measuring: sizes, spacing, lengths, measurements."),
    ("set-square", "📐", "Layout and geometry: positions, alignment, rectangles, grids."),
    ("abc", "🔤", "Text and type: fonts, typography, characters, Unicode, spelling."),
    ("numbers", "🔢", "Numbers: numeric formats, IDs, versions, counting up."),
    ("speaking-head", "🗣️", "Languages: translation, localization, speech."),
];

/// How a picture is drawn when `[emblems] prompt` says nothing. Settings shows it in the prompt's
/// box until you write your own (SettingsDialog.tsx `DRAWN_STYLE`).
pub const DRAWN_STYLE: &str = "Flat colors and a bold, simple shape with a dark outline, centered on a plain white background.";

/// How many pixels a side a kept picture is: twice the 20 points of a session header's emblem,
/// for a Retina screen, with room to spare.
pub const PICTURE_PX: usize = 64;
/// And a bot's face, which shows at 48 points on the desktop (DesktopBot.tsx): sharp on a Retina
/// screen there and bigger, in a few tens of kilobytes. One kept at 64 before stays so until it's
/// drawn or given again: the drawing it was made from isn't kept.
pub const FACE_PX: usize = 256;

/// The largest picture file read for an emblem (`picture_file`), and the most pixels a side of
/// any picture decoded: what's held while it's made small is four bytes a pixel.
const GIVEN_MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
/// The largest emblem picture taken from the command or another device (`keep_given`), which made
/// it small already: a 64-pixel PNG is a few kilobytes.
const GIVEN_PNG_MAX: usize = 256 * 1024;

/// How long whoever asks for a picture drawn by hand waits for it: as long as a drawing is let run
/// (codex/draw.rs, antigravity/draw.rs), with room.
pub const DRAW_WAIT: Duration = Duration::from_secs(330);

/// How likely, next to the likeliest, an emoji must be for a session to get it in place of one
/// a session beside it shows: below this, the two share one rather than one getting an emoji
/// that doesn't fit.
const NEARLY: f64 = 0.25;

/// Sessions quiet for longer than this aren't given one or counted among a project's current
/// ones: turning emblems on shouldn't ask about every session of the past two weeks.
const RECENT_MS: i64 = 2 * DAY_MS;
/// Emblems of sessions not seen for this long are dropped from emblems.json.
const KEEP_MS: i64 = 30 * DAY_MS;
/// How long a session whose emblem failed waits before it's tried again, and how long no
/// drawing starts after one failed: what failed it (an account signed out, out of usage)
/// fails the next one too.
const RETRY_MS: i64 = 5 * 60_000;

/// What the session is about, for Jev or the account that draws: the first prompt you gave it,
/// else the latest where its harness keeps only that (OpenCode). None while it has been sent
/// nothing: its title then is its harness's word for an empty one ("Codex thread"), which an
/// emblem kept for its life mustn't be picked from.
pub fn about(s: &Session) -> Option<&str> {
    [s.first_prompt.as_deref(), s.last_prompt.as_deref()].into_iter().flatten().map(str::trim).find(|p| !p.is_empty())
}

/// What an emblem is picked for: a session, or a schedule, whose sessions show what it's given,
/// or a bot's face.
pub struct Subject<'a> {
    title: &'a str,
    /// A bot's face: drawn as a robot of some shape (`draw_prompt`), picked for what it looks after.
    bot: bool,
    /// What it's asked to do, for what the title doesn't say.
    prompt: Option<&'a str>,
    /// The prompt is only the latest it was given, where its harness keeps only that.
    latest: bool,
    color: Option<&'a str>,
    /// What its picture is to show, in the words someone gave (`asked`): drawn as they say, from
    /// them and its title alone.
    ask: Option<&'a str>,
}

impl<'a> From<&'a Session> for Subject<'a> {
    fn from(s: &'a Session) -> Subject<'a> {
        let prompt = about(s);
        let latest = prompt.is_some_and(|p| s.first_prompt.as_deref().is_none_or(|f| f.trim() != p));
        Subject { title: &s.title, bot: false, prompt, latest, color: s.color.as_deref(), ask: None }
    }
}

impl<'a> From<&'a Schedule> for Subject<'a> {
    fn from(s: &'a Schedule) -> Subject<'a> {
        Subject { title: s.name.trim(), bot: false, prompt: Some(s.run.prompt.trim()).filter(|p| !p.is_empty()), latest: false, color: None, ask: None }
    }
}

impl<'a> From<&'a crate::bots::Bot> for Subject<'a> {
    fn from(b: &'a crate::bots::Bot) -> Subject<'a> {
        Subject { title: b.name.trim(), bot: true, prompt: Some(b.prompt.trim()).filter(|p| !p.is_empty()), latest: false, color: None, ask: worded(b.drawn_as.as_deref()) }
    }
}

impl<'a> Subject<'a> {
    /// The subject, its picture drawn as `ask` says where it says anything (`worded`), as asked by
    /// hand: `codealong session emblem --draw`, `bot edit --draw`, Draw in Bot settings.
    pub fn asked(mut self, ask: Option<&'a str>) -> Subject<'a> {
        if let Some(ask) = worded(ask) {
            self.ask = Some(ask);
        }
        self
    }
}

/// Words that say something, trimmed; None for none or only spaces.
pub fn worded(words: Option<&str>) -> Option<&str> {
    words.map(str::trim).filter(|w| !w.is_empty())
}

/// What the key the engine asked under stands for: a schedule (`schedule_key`), a bot (`bot_key`)
/// or a session.
pub fn subject<'a>(board: &'a Board, key: &str) -> Option<Subject<'a>> {
    if let Some(id) = key.strip_prefix(SCHEDULE) {
        return board.schedules.iter().find(|i| i.schedule.id == id).map(|i| Subject::from(&i.schedule));
    }
    if let Some(id) = key.strip_prefix(BOT) {
        return board.bots.iter().find(|i| i.bot.id == id).map(|i| Subject::from(&i.bot));
    }
    board.session(key).map(|(_, s)| Subject::from(s))
}

/// How a schedule's key starts, which no session's does (`harness:account:id`).
const SCHEDULE: &str = "schedule:";

/// How a bot's key starts, which no session's or schedule's does.
const BOT: &str = "bot:";

/// A schedule's key among the sessions' in emblems.json.
pub fn schedule_key(id: &str) -> String {
    format!("{SCHEDULE}{id}")
}

/// A bot's key among the sessions' in emblems.json, which keeps its picture.
pub fn bot_key(id: &str) -> String {
    format!("{BOT}{id}")
}

/// How many pixels a side the picture kept under `key` is: a bot's face `FACE_PX`, any other
/// emblem `PICTURE_PX`.
pub fn side_of(key: &str) -> usize {
    if key.starts_with(BOT) {
        FACE_PX
    } else {
        PICTURE_PX
    }
}

/// A bot, as the emblems go by it (`Store::bots`).
pub struct Botted<'a> {
    pub id: &'a str,
    /// Its sessions on this Mac's board, by key (bots/mod.rs `sessions`).
    pub sessions: Vec<String>,
    /// It has a face, an emoji or a picture asked for, which its sessions show in place of their own.
    pub face: bool,
    /// When its picture was asked for (`Bot::drawn`), where the account that draws may read it.
    pub draw: Option<i64>,
}

/// A schedule that starts sessions, as the emblems go by it. One that only sends to a session
/// isn't one: that session was there before it, and goes on being itself.
pub struct Scheduled<'a> {
    pub id: &'a str,
    /// The project of the worktree it runs in.
    pub project: &'a str,
    /// Its own sessions on this Mac's board, by key (schedules/mod.rs `own_sessions`).
    pub sessions: Vec<String>,
    /// This Mac asks for its emblem while it has none (schedules/mod.rs `asks_emblem`).
    pub asks: bool,
}

/// Whether the session counts among those it's set apart from: not archived and active lately,
/// or running.
fn current(s: &Session, now: i64) -> bool {
    !s.archived && (s.live || now - s.last_activity < RECENT_MS)
}

/// Whether the session gets an emblem of its own: not a run nobody is at, nor a helper, which
/// shows the emblem of the session it works for.
fn has_own(s: &Session) -> bool {
    !s.headless && s.helper.as_ref().and_then(|h| h.parent.as_ref()).is_none()
}

/// A session's color as its harness names it (`Session::color`): one of the colors Claude Code's
/// `/color` takes, which a picture drawn for it is mostly in. None for its default or one it
/// doesn't take.
pub fn harness_color(name: &str) -> Option<String> {
    let name = name.trim().to_lowercase();
    ["red", "blue", "green", "yellow", "purple", "orange", "pink", "cyan"].contains(&name.as_str()).then_some(name)
}

/// The emoji by its name in `EMOJI`.
fn emoji_named(name: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    EMOJI.iter().find(|e| e.0 == name)
}

/// The emoji in `EMOJI` that's `glyph`, with or without the variation selector that asks for it
/// drawn as an emoji.
fn emoji_of_glyph(glyph: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let bare = |g: &str| g.trim_end_matches('\u{fe0f}').to_string();
    EMOJI.iter().find(|e| bare(e.1) == bare(glyph))
}

/// What an emoji given by hand is called in its tooltip: its name in `EMOJI` where it's one of
/// those, else nothing.
pub fn emoji_name(glyph: &str) -> String {
    emoji_of_glyph(glyph).map(|e| e.0.replace('-', " ")).unwrap_or_default()
}

/// One emoji, as it's written to be given by hand: any one, not only `EMOJI`'s, with the marks that
/// join or vary it (a skin tone, a flag's pair of letters, a family joined by zero-width joiners, a
/// keycap). Anything else, two of them or words, is turned down in plain words.
pub fn one_emoji(text: &str) -> Result<String> {
    let e = text.trim();
    let refuse = || anyhow!("“{}” isn't one emoji: give one, such as 🦜 or 🛡️.", crate::util::clip(e, 40));
    if e.is_empty() {
        bail!("Give an emoji, such as 🦜 or 🛡️.");
    }
    // A long one is a family or a flag of a region: seven code points or so; past this it's more than one.
    if e.chars().count() > 16 {
        return Err(refuse());
    }
    let chars: Vec<char> = e.chars().collect();
    let mut wholes = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let joined = i > 0 && chars[i - 1] == '\u{200d}';
        // Before what's an emoji itself, which a skin tone is among.
        if mark(c) {
            i += 1;
            continue;
        }
        if regional(c) {
            // A flag is two of these: one emoji.
            if !chars.get(i + 1).copied().is_some_and(regional) {
                return Err(refuse());
            }
            wholes += 1;
            i += 2;
            continue;
        }
        let keycap = (c.is_ascii_digit() || c == '#' || c == '*') && chars[i + 1..].contains(&'\u{20e3}');
        if !pictographic(c) && !keycap {
            return Err(refuse());
        }
        wholes += usize::from(!joined);
        i += 1;
    }
    if wholes != 1 {
        return Err(refuse());
    }
    Ok(e.to_string())
}

/// A code point that's an emoji, or a symbol drawn as one with its variation selector.
fn pictographic(c: char) -> bool {
    matches!(c as u32,
        0xa9 | 0xae | 0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21aa | 0x231a..=0x23ff | 0x24c2
        | 0x25aa..=0x25fe | 0x2600..=0x27bf | 0x2934..=0x2935 | 0x2b05..=0x2b55 | 0x3030 | 0x303d
        | 0x3297 | 0x3299 | 0x1f000..=0x1f1e5 | 0x1f200..=0x1faff)
}

/// A regional indicator letter, two of which are a flag.
fn regional(c: char) -> bool {
    matches!(c as u32, 0x1f1e6..=0x1f1ff)
}

/// What joins emoji or varies one: a zero-width joiner, a variation selector, a skin tone, a
/// keycap's frame, the tags of a region's flag.
fn mark(c: char) -> bool {
    matches!(c as u32, 0x200d | 0xfe0e | 0xfe0f | 0x1f3fb..=0x1f3ff | 0x20e3 | 0xe0020..=0xe007f)
}

/// Jev's question: which emoji stands for what the session works on, or what a bot looks after.
pub fn emoji_request<'a>(s: impl Into<Subject<'a>>, model: &str) -> Value {
    let s = s.into();
    let mut state = Map::new();
    if s.bot {
        state.insert("bot's name".into(), json!(crate::util::clip(s.title, 200)));
        if let Some(p) = s.prompt {
            state.insert("its standing prompt".into(), json!(crate::util::clip(p, 600)));
        }
    } else {
        state.insert("session title".into(), json!(crate::util::clip(s.title, 200)));
        if let Some(p) = s.prompt {
            let said = if s.latest { "latest prompt" } else { "first prompt" };
            state.insert(said.into(), json!(crate::util::clip(p, 600)));
        }
    }
    let instructions = if s.bot {
        "Which emoji best stands for what this bot, an agent kept going under a name of its own, looks after? Go by its subject, not by its being an agent. A playful match is good: a thing its subject brings to mind."
    } else {
        "Which emoji best stands for what this coding session works on? Go by its subject, not by the kind of work every session does (writing code, reviewing it, committing). A playful match is good: a thing its subject brings to mind."
    };
    jev::body(
        model,
        Value::Object(state),
        json!({
            "emoji": {
                "type": "choice",
                "instructions": instructions,
                "criteria": Value::Object(EMOJI.iter().map(|(name, _, about)| (name.to_string(), json!(about))).collect()),
            },
        }),
    )
}

/// The emoji a session gets from Jev's ranking (`jev::choice`, the likeliest first): the
/// likeliest that no session beside it shows (`taken`, by name), among those nearly as likely as
/// the first; else the first. None when Jev named none of `EMOJI`.
pub fn pick_emoji(ranking: &[(String, f64)], taken: &[String]) -> Option<&'static str> {
    let known: Vec<(&'static str, f64)> = ranking.iter().filter_map(|(name, p)| emoji_named(name).map(|e| (e.0, *p))).collect();
    let top = known.first()?.1;
    known.iter().find(|(name, p)| *p >= top * NEARLY && !taken.iter().any(|t| t == name)).or(known.first()).map(|(name, _)| *name)
}

/// What the account that draws is asked: one thing that stands for what the session works on,
/// not what the sessions beside it show (`taken`), mostly in the color its harness gives it,
/// drawn as `style` says (`DRAWN_STYLE` when it says nothing), and its name after. Asked for in
/// words (`Subject::asked`), it's what they say, from them and the session's title alone.
pub fn draw_prompt<'a>(s: impl Into<Subject<'a>>, taken: &[String], style: &str) -> String {
    let s = s.into();
    if s.bot {
        return bot_draw_prompt(&s, taken, style, s.ask);
    }
    let mut p = String::from("Draw an emblem for a coding session with your image generation tool: one picture. Use the tool directly; don't read any files or skills, and don't write code.\n\n");
    p.push_str(&format!("The session is called “{}”.", crate::util::clip(s.title, 200)));
    if let Some(asked) = s.prompt.filter(|a| s.ask.is_none() && a.trim() != s.title.trim()) {
        p.push_str(&format!(" It was asked: “{}”", crate::util::clip(asked, 600)));
    }
    p.push_str("\n\nPick one thing you can name in a word or two (an object, an animal, a plant, a place) that stands for what it works on; a pun is welcome. Draw only that thing, big, filling most of a square picture. It's shown at 16 to 20 pixels, so: one bold shape, no text or letters, no fine detail.");
    if !taken.is_empty() {
        p.push_str(&format!(" The sessions beside it show {}, so pick something else.", crate::util::listed(taken, "and")));
    }
    if let Some(color) = s.color {
        p.push_str(&format!(" Make it mostly {color}."));
    }
    if let Some(ask) = s.ask {
        p.push_str(&format!("\n\nWhat to draw is asked for in words, which come before the above: “{}”. Draw what they say, still one bold shape filling most of the square.", crate::util::clip(ask, 600)));
    }
    let style = if style.trim().is_empty() { DRAWN_STYLE } else { style.trim() };
    p.push_str(&format!("\n\nHow to draw it: {style}\n\nOnce it's drawn, answer with only the thing's name, in a word or two."));
    p
}

/// A picture drawn for a bot in its settings (calls.rs `draw_bot_face`): the kept image's name and
/// what it shows. Picked, it's its face once the bot is saved (`Store::chosen`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DrawnFace {
    pub picture: String,
    pub name: String,
    /// The words it was drawn as, which the bot keeps once it wears it (`Bot::drawn_as`), so a
    /// picture drawn again without new words is of what they say. Macs before 2026-12-12 sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub asked: Option<String>,
}

/// What the account that draws is asked for a bot's face as it's drawn by hand (in its settings,
/// `bot edit --draw`): as `bot_draw_prompt`, of what you asked for (`ask`), when you said, else of
/// the words it was drawn as last (`Bot::drawn_as`).
pub fn bot_face_prompt(bot: &crate::bots::Bot, taken: &[String], style: &str, ask: Option<&str>) -> String {
    let s = Subject::from(bot).asked(ask);
    bot_draw_prompt(&s, taken, style, s.ask)
}

/// What one drawn by hand for a bot is drawn as: the words asked with it, or with none, those it
/// was drawn as last (`bot_face_prompt`).
pub fn bot_face_words(bot: &crate::bots::Bot, ask: Option<&str>) -> Option<String> {
    worded(ask).or(worded(bot.drawn_as.as_deref())).map(str::to_string)
}

/// What the account that draws is asked for a bot's face: a robot, of whatever shape, that stands
/// for what the bot looks after, so the bots read as bots beside the sessions' emblems and apart
/// from each other (`taken`, the other bots' pictures), drawn as `style` says, its name after.
/// What you asked for in its settings (`ask`) comes first, a robot where it doesn't say.
fn bot_draw_prompt(s: &Subject, taken: &[String], style: &str, ask: Option<&str>) -> String {
    let mut p = String::from("Draw a face for a bot with your image generation tool: one picture. Use the tool directly; don't read any files or skills, and don't write code.\n\n");
    p.push_str(&format!("The bot is an agent that's kept going under a name of its own: “{}”.", crate::util::clip(s.title, 200)));
    if let Some(told) = s.prompt.filter(|a| a.trim() != s.title.trim()) {
        p.push_str(&format!(" It's told: “{}”", crate::util::clip(told, 600)));
    }
    p.push_str("\n\nDraw a robot, of any shape you like (a round droid, a boxy robot, a little drone, a robot animal), that stands for what it looks after: give it one thing that says so, something it holds or wears, or its shape; a pun is welcome. Draw only that robot, big, filling most of a square picture. It's shown at 16 to 20 pixels, so: one bold shape, no text or letters, no fine detail.");
    if !taken.is_empty() {
        p.push_str(&format!(" The other bots are {}, so make it look different from them.", crate::util::listed(taken, "and")));
    }
    if let Some(ask) = ask {
        p.push_str(&format!("\n\nIts user asks for this, which comes before the above: “{}”. Draw it as they ask, a robot where they don't say otherwise, still one bold shape.", crate::util::clip(ask, 600)));
    }
    let style = if style.trim().is_empty() { DRAWN_STYLE } else { style.trim() };
    p.push_str(&format!("\n\nHow to draw it: {style}\n\nOnce it's drawn, answer with only what it is, in a word or two."));
    p
}

/// A project icon drawn from the requested description alone.
pub fn project_prompt(words: &str) -> std::result::Result<String, String> {
    let words = worded(Some(words)).ok_or("Say what to draw for the project icon.")?;
    Ok(format!("Use your image generation tool directly to draw one project icon. Use no files, skills or code. Make it readable at 12 to 16 pixels, filling most of a square. Draw this: {}\n\n{DRAWN_STYLE} Codealong removes the white background.", crate::util::clip(words, 600)))
}

/// The emoji for a bot's face, likeliest first, as Jev ranks them for its name and standing
/// prompt (`emoji_request`), those the other bots wear (`taken`) after the rest: what Bot settings
/// offers as you name one, and again for another. Read only by a decision model its account and
/// its folder's project let read it (decisions.rs `for_bot`).
pub fn suggest_for_bot(cfg: &crate::config::Config, board: &Board, bot: &crate::bots::Bot, taken: &[String]) -> Result<Vec<String>> {
    if bot.name.trim().is_empty() {
        bail!("Name it first.");
    }
    let decider = crate::decisions::for_bot(cfg, &board.lanes, bot).ok_or_else(|| anyhow!("No decision model may read what it's for here, so none picks its emoji: type one."))?;
    let answer = crate::decisions::ask(jev::Feature::Emblems, &decider, &emoji_request(bot, decider.model()))?;
    Ok(ranked_for_bot(&jev::choice(&answer, "emoji"), taken))
}

/// The emoji of a ranking (`jev::choice`), likeliest first, those in `taken` after the rest.
fn ranked_for_bot(ranking: &[(String, f64)], taken: &[String]) -> Vec<String> {
    let known: Vec<&str> = ranking.iter().filter_map(|(name, _)| emoji_named(name).map(|e| e.1)).collect();
    let (free, worn): (Vec<&str>, Vec<&str>) = known.into_iter().partition(|e| !taken.iter().any(|t| t == e));
    free.into_iter().chain(worn).map(str::to_string).collect()
}

/// Has `account` draw what `prompt` asks, in `cwd`, kept `side` pixels a side (`side_of`): the
/// kept picture's name (`<hash>.png`) and what it shows, as the account said.
pub fn draw(account: &AccountCfg, cwd: &Path, prompt: &str, side: usize) -> Result<(String, String)> {
    let adapter = crate::harness::of(account).ok_or_else(|| anyhow!("{} isn't an account Codealong knows how to run.", account.name))?;
    std::fs::create_dir_all(cwd).with_context(|| format!("making {}", cwd.display()))?;
    let pictures = adapter.pictures().ok_or_else(|| anyhow!("{} can't draw pictures.", adapter.harness().word()))?;
    let drawn = pictures.draw(&crate::harness::Ctx::of(account), cwd, prompt)?;
    let picture = keep(&shrink(&drawn.image, side)?).with_context(|| format!("Codealong couldn't keep the picture {} drew", account.name))?;
    Ok((picture, name_of(&drawn.said)))
}

/// An emblem's picture, made small, kept as kept images are: its name, `<hash>.png`.
fn keep(small: &[u8]) -> Result<String> {
    let kept = crate::attachments::keep_image_in(&crate::attachments::images_dir(), small).ok_or_else(|| anyhow!("Codealong couldn't keep the picture."))?;
    Ok(kept.strip_prefix(crate::attachments::IMAGES).unwrap_or(&kept).to_string())
}

/// `draw`, for a picture someone asked for and waits on (`codealong session emblem --draw`, Bot
/// settings' Draw): one at a time, since each holds what asked for it for a minute or so and
/// spends an image turn; another asked for meanwhile is turned down, saying so.
pub fn draw_by_hand(account: &AccountCfg, prompt: &str, side: usize) -> Result<(String, String)> {
    static BY_HAND: Mutex<()> = Mutex::new(());
    let _one = match BY_HAND.try_lock() {
        Ok(one) => one,
        // One that panicked drew nothing, and is over.
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => bail!("Another picture asked for is being drawn: try again once it's done, in a minute or so."),
    };
    draw(account, &drawing_dir(), prompt, side)
}

/// Where the account that draws runs: a folder of Codealong's own, with nothing in it to read.
pub fn drawing_dir() -> PathBuf {
    crate::config::support_dir().join("emblem-drawing")
}

/// The thing's name from what the account answered after drawing: its last line, without
/// quotes, marks or a full stop.
fn name_of(said: &str) -> String {
    let line = said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("");
    let name = line.trim_matches(|c: char| "\"'`*_.“”‘’".contains(c)).trim();
    if name.is_empty() {
        "picture".to_string()
    } else {
        crate::util::clip(name, 40)
    }
}

/* ---- Pictures ---- */

/// A drawn picture made an emblem: a plain white background around the thing made clear, cut
/// to a square around what's left with a little room, scaled down to `n` pixels a side
/// (`side_of`) by averaging, and written as a PNG.
pub fn shrink(png_bytes: &[u8], n: usize) -> Result<Vec<u8>> {
    let (w, h, mut px) = decode(png_bytes)?;
    clear_white(&mut px, w, h);
    let (x0, y0, side) = square_around(&px, w, h);
    encode(&scale_down(&px, w, h, (x0, y0, side), n), n)
}

/// A picture given for an emblem by hand (`picture_file`), made one as a drawn one is (`shrink`):
/// a plain white background around the thing made clear and the picture cut to it. One with
/// nothing clear or white round it, a photo say, is cut to the square in its middle, rather than
/// shrunk whole into a square with clear bands. Made `n` pixels a side (`side_of`).
pub fn given_picture(bytes: &[u8], n: usize) -> Result<Vec<u8>> {
    let (w, h, mut px) = decode(bytes)?;
    clear_white(&mut px, w, h);
    let at = if px.chunks_exact(4).all(|p| p[3] == 255) {
        let side = w.min(h);
        (((w - side) / 2) as i64, ((h - side) / 2) as i64, side as i64)
    } else {
        square_around(&px, w, h)
    };
    encode(&scale_down(&px, w, h, at, n), n)
}

/// A project logo is supplied as finished artwork. Fit it inside the square without
/// cropping its edges or clearing white (the mark itself can be white on transparent).
fn project_png(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() > crate::attachments::MAX_IMAGE_BYTES {
        bail!("Choose a project image of 20 MB or less.");
    }
    if crate::attachments::image_kind(bytes).is_none() {
        bail!("Choose {} for the project image.", picture_kinds());
    }
    let (w, h, px) = decode(bytes)?;
    let side = w.max(h) as i64;
    let at = ((w as i64 - side) / 2, (h as i64 - side) / 2, side);
    encode(&scale_down(&px, w, h, at, PICTURE_PX), PICTURE_PX)
}

/// Keeps a small local copy, shared by Settings and `project icon --picture`.
pub fn keep_project_picture(bytes: &[u8]) -> Result<String> {
    keep(&project_png(bytes)?)
}

/// What a picture for an emblem may be, in words.
fn picture_kinds() -> &'static str {
    if crate::os::current() == crate::os::Os::MacOs {
        "a PNG, JPEG, GIF or WebP"
    } else {
        "a PNG"
    }
}

/// The picture in the file at `path`, made an emblem (`given_picture`), as the command reads it:
/// a copy, never the path, held to `GIVEN_MAX_BYTES` and to what `decode` reads, and anything
/// else refused in plain words. Made `n` pixels a side (`side_of`).
pub fn picture_file(path: &Path, n: usize) -> Result<Vec<u8>> {
    let shown = crate::util::tilde(path);
    let meta = std::fs::metadata(path).map_err(|_| anyhow!("There's no file at {shown}."))?;
    if meta.is_dir() {
        bail!("{shown} is a folder: give a picture file.");
    }
    if meta.len() > GIVEN_MAX_BYTES {
        bail!("{shown} is over {} MB: give a smaller picture.", GIVEN_MAX_BYTES / (1024 * 1024));
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {shown}"))?;
    let reads = match crate::attachments::image_kind(&bytes) {
        Some("png") => true,
        Some(_) => crate::os::current() == crate::os::Os::MacOs,
        None => false,
    };
    if !reads {
        bail!("{shown} isn't a picture Codealong reads: give {}.", picture_kinds());
    }
    given_picture(&bytes, n).map_err(|e| anyhow!("{shown} didn't read as a picture ({e}). Give {}.", picture_kinds()))
}

/// An emblem's picture as the command or another device sends it, made small already
/// (`given_picture`): held to `GIVEN_PNG_MAX` and to a PNG of at most 256 pixels a side, read and
/// written anew here, and kept as kept images are. Its kept name, `<hash>.png`.
pub fn keep_given(png: &[u8]) -> Result<String> {
    keep(&given_small(png)?)
}

/// What `keep_given` keeps of a picture: read and written anew, at the size it came at where
/// that's an emblem's or a bot's face's (`side_of`), else made an emblem.
fn given_small(png: &[u8]) -> Result<Vec<u8>> {
    if png.len() > GIVEN_PNG_MAX {
        bail!("That picture is too big for an emblem. `codealong session emblem --picture <file>` makes one small.");
    }
    // Only a PNG: what another device sends is never handed to another program to read.
    if crate::attachments::image_kind(png) != Some("png") {
        bail!("An emblem's picture comes as a PNG.");
    }
    let (w, h, px) = decode_within(png, FACE_PX as u32)?;
    if w == h && (w == PICTURE_PX || w == FACE_PX) {
        encode(&px, w)
    } else {
        given_picture(png, PICTURE_PX)
    }
}

/// A picture of another format (an Antigravity drawing is a JPEG, antigravity/draw.rs) as a PNG,
/// by macOS's own `sips`.
fn as_png(bytes: &[u8], ext: &str) -> Option<Vec<u8>> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let src = std::env::temp_dir().join(format!("codealong-drawn-{pid}-{id}.{ext}"));
    let dst = std::env::temp_dir().join(format!("codealong-drawn-{pid}-{id}.png"));
    let (src_s, dst_s) = (src.to_str()?, dst.to_str()?);
    std::fs::write(&src, bytes).ok()?;
    let ok = crate::procs::run("/usr/bin/sips", &["-s", "format", "png", src_s, "--out", dst_s], None, Duration::from_secs(20)).is_ok();
    let out = if ok { std::fs::read(&dst).ok() } else { None };
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
    out
}

/// A PNG's (or on macOS, another image format's) pixels as RGBA, 8 bits a channel: its width,
/// height and pixels.
pub fn decode(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
    decode_within(bytes, MAX_SIDE)
}

/// `decode`, of a picture of at most `max_side` pixels a side, which is turned down before its
/// pixels are read.
fn decode_within(bytes: &[u8], max_side: u32) -> Result<(usize, usize, Vec<u8>)> {
    let png_owned;
    let bytes = if crate::attachments::image_kind(bytes) == Some("png") {
        bytes
    } else if let Some(ext) = crate::attachments::image_kind(bytes).filter(|_| crate::os::current() == crate::os::Os::MacOs) {
        png_owned = as_png(bytes, ext).ok_or_else(|| anyhow!("The drawing isn't a PNG Codealong can read"))?;
        &png_owned
    } else {
        bytes
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().context("The drawing isn't a PNG Codealong can read")?;
    let (iw, ih) = (reader.info().width, reader.info().height);
    if iw > max_side || ih > max_side {
        bail!("The picture is {iw} by {ih} pixels; at most {max_side} a side is read.");
    }
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| anyhow!("The drawing is too big to read."))?];
    let info = reader.next_frame(&mut buf).context("The drawing isn't a PNG Codealong can read")?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => bail!("The drawing's colors didn't read."),
    };
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        bail!("The drawing is empty.");
    }
    Ok((w, h, rgba))
}

/// Whether a pixel is the plain white a picture is drawn on, or already clear.
fn background(p: &[u8]) -> bool {
    p[3] < 16 || (p[0] >= 230 && p[1] >= 230 && p[2] >= 230)
}

/// Makes the white a picture is drawn on clear, so it sits on any window: every pixel of it
/// that reaches the edge, when most of the edge is white (a picture that fills its square keeps
/// it). The thing's own light edge, where it was blended into the white, is made partly clear
/// and unblended, so no white rim shows on a dark window.
fn clear_white(px: &mut [u8], w: usize, h: usize) {
    let at = |x: usize, y: usize| (y * w + x) * 4;
    let edge: Vec<(usize, usize)> = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)])).collect();
    if edge.iter().filter(|(x, y)| background(&px[at(*x, *y)..at(*x, *y) + 4])).count() * 2 < edge.len() {
        return;
    }
    let mut clear = vec![false; w * h];
    let mut stack: Vec<(usize, usize)> = edge.into_iter().filter(|(x, y)| background(&px[at(*x, *y)..at(*x, *y) + 4])).collect();
    while let Some((x, y)) = stack.pop() {
        if clear[y * w + x] {
            continue;
        }
        clear[y * w + x] = true;
        let next = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
        for (nx, ny) in next {
            if nx < w && ny < h && !clear[ny * w + nx] && background(&px[at(nx, ny)..at(nx, ny) + 4]) {
                stack.push((nx, ny));
            }
        }
    }
    // Lighter than this, a pixel beside the background is taken as partly white.
    const SOFT: f64 = 170.0;
    for y in 0..h {
        for x in 0..w {
            let i = at(x, y);
            if clear[y * w + x] {
                px[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let beside = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)].iter().any(|(nx, ny)| *nx < w && *ny < h && clear[ny * w + nx]);
            let light = f64::from(px[i].min(px[i + 1]).min(px[i + 2]));
            if beside && light > SOFT {
                let a = ((255.0 - light) / (255.0 - SOFT)).clamp(0.05, 1.0);
                for c in 0..3 {
                    px[i + c] = ((f64::from(px[i + c]) - 255.0 * (1.0 - a)) / a).clamp(0.0, 255.0) as u8;
                }
                px[i + 3] = (f64::from(px[i + 3]) * a) as u8;
            }
        }
    }
}

/// The square a picture is cut to: around what isn't clear, with a twentieth of room on each
/// side, centered on it; the whole picture's when none of it, or all of it, is clear. It can
/// reach past the picture's edges, which are clear there.
fn square_around(px: &[u8], w: usize, h: usize) -> (i64, i64, i64) {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[(y * w + x) * 4 + 3] > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 || y1 <= y0 || (x0, y0, x1, y1) == (0, 0, w, h) {
        let side = w.max(h) as i64;
        return ((w as i64 - side) / 2, (h as i64 - side) / 2, side);
    }
    let (bw, bh) = ((x1 - x0) as i64, (y1 - y0) as i64);
    let side = (bw.max(bh) as f64 * 1.1).ceil() as i64;
    let (cx, cy) = (x0 as i64 + bw / 2, y0 as i64 + bh / 2);
    (cx - side / 2, cy - side / 2, side.max(1))
}

/// The square `at` (left, top, side) scaled to `n` pixels a side, each the average of the
/// pixels it covers, weighted by how clear they are so a clear pixel's color doesn't darken the
/// edge. Past the picture's edges counts as clear.
fn scale_down(px: &[u8], w: usize, h: usize, at: (i64, i64, i64), n: usize) -> Vec<u8> {
    let (left, top, side) = at;
    let span = |o: usize, from: i64| (from + (o as i64 * side) / n as i64, from + ((o as i64 + 1) * side) / n as i64);
    let mut out = vec![0u8; n * n * 4];
    for oy in 0..n {
        let (sy0, sy1) = span(oy, top);
        for ox in 0..n {
            let (sx0, sx1) = span(ox, left);
            let (mut rgb, mut alpha, mut count) = ([0f64; 3], 0f64, 0f64);
            for sy in sy0..sy1.max(sy0 + 1) {
                for sx in sx0..sx1.max(sx0 + 1) {
                    count += 1.0;
                    if sx < 0 || sy < 0 || sx as usize >= w || sy as usize >= h {
                        continue;
                    }
                    let i = (sy as usize * w + sx as usize) * 4;
                    let a = f64::from(px[i + 3]) / 255.0;
                    for c in 0..3 {
                        rgb[c] += f64::from(px[i + c]) * a;
                    }
                    alpha += a;
                }
            }
            let o = (oy * n + ox) * 4;
            if alpha > 0.0 {
                for c in 0..3 {
                    out[o + c] = (rgb[c] / alpha).round().clamp(0.0, 255.0) as u8;
                }
            }
            out[o + 3] = (alpha / count * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// RGBA pixels, `n` a side, as a PNG.
fn encode(px: &[u8], n: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, n as u32, n as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(px)?;
        writer.finish()?;
    }
    Ok(out)
}

/* ---- Kept emblems ---- */

/// What a session was given. Emblems kept before 2026-10-27, icons on colors, read as neither
/// and are given again.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// The emoji Jev picked, by its name in `EMOJI`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// The picture drawn for it: a kept image's name, `<hash>.png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// What the picture shows, as the account that drew it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<String>,
    /// When the session was last seen, to drop old ones.
    pub seen_at: i64,
    /// The schedule it took this from (`Store::inherit`), by its key: it asks for none of its own,
    /// though its run has long gone from what the schedule keeps of its runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    /// When its picture was drawn, for a bot asked for another since (`Store::bots`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_at: Option<i64>,
    /// The emblem given it by hand (`Store::give`), which it shows in place of what it was given
    /// above, whatever kind is on. Builds before 2026-12-12 leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<Given>,
}

/// An emblem given a session by hand (`codealong session emblem`): an emoji, any one (`one_emoji`),
/// or a picture, from a file (`given_picture`) or drawn as it was asked (`draw_by_hand`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Given {
    /// The emoji itself, as it was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// The picture: a kept image's name, `<hash>.png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// What it shows, for its tooltip.
    #[serde(default)]
    pub name: String,
    /// The words its picture was drawn as, which one drawn again without new words is drawn as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
}

impl Given {
    pub fn shown(&self) -> Option<Emblem> {
        (self.emoji.is_some() || self.picture.is_some()).then(|| Emblem { emoji: self.emoji.clone(), picture: self.picture.clone(), name: self.name.clone() })
    }
}

impl Kept {
    /// What it shows when emblems are `kind`: the one given it by hand, whatever the kind; its
    /// emoji, or its picture, with its emoji where it has one for the windows to show when the
    /// picture doesn't load, else its emoji until it has a picture.
    fn shown(&self, kind: EmblemKind) -> Option<Emblem> {
        if let Some(given) = &self.given {
            return given.shown();
        }
        let emoji = || self.emoji.as_deref().and_then(emoji_named).map(|(name, emoji, _)| Emblem { emoji: Some(emoji.to_string()), picture: None, name: name.replace('-', " ") });
        match kind {
            EmblemKind::Off => None,
            EmblemKind::Emoji => emoji(),
            EmblemKind::Drawn => match &self.picture {
                Some(p) => Some(Emblem { emoji: emoji().and_then(|e| e.emoji), picture: Some(p.clone()), name: self.drawn.clone().unwrap_or_default() }),
                None => emoji(),
            },
        }
    }

    /// Whether it has what emblems of `kind` show: one given by hand stands for any.
    fn has(&self, kind: EmblemKind) -> bool {
        if self.given.is_some() {
            return true;
        }
        match kind {
            EmblemKind::Off => true,
            EmblemKind::Emoji => self.emoji.is_some(),
            EmblemKind::Drawn => self.picture.is_some(),
        }
    }

    /// Whether it shows what `other` shows, whenever each was seen and wherever it came from.
    fn shows_as(&self, other: &Kept) -> bool {
        (&self.emoji, &self.picture, &self.drawn) == (&other.emoji, &other.picture, &other.drawn)
    }
}

/// Emblems by session key, as emblems.json keeps them.
#[derive(Default)]
pub struct Store {
    pub kept: HashMap<String, Kept>,
    /// Each current session's project, as the last look found them, and each schedule's: what
    /// the sessions beside one show is asked of these.
    projects: HashMap<String, String>,
    /// The sessions that show a schedule's emblem rather than one of their own, each with its
    /// schedule's key.
    schedule_of: HashMap<String, String>,
    /// The sessions that show a bot's face rather than one of their own, each with its bot's key.
    bot_of: HashMap<String, String>,
    /// The schedules that start sessions, by key, each with its project and whether this Mac asks
    /// for its emblem.
    schedules: Vec<(String, String, bool)>,
    /// The schedules whose picture another of your machines drew and this Mac is still fetching
    /// (`heard`): none is drawn here in its place.
    coming: std::collections::HashSet<String>,
    /// Sessions whose emblem failed, and when: tried again only after a while.
    failed: HashMap<String, i64>,
    /// The session whose picture is being drawn, and since when (`start_drawing`).
    pub drawing: Option<String>,
    drawing_since: Option<i64>,
    /// When a drawing last failed.
    draw_failed: Option<i64>,
    /// emblems.json was there and didn't read, so what's kept here isn't all it holds.
    unread: bool,
    dirty: bool,
}

fn path() -> PathBuf {
    crate::config::support_dir().join("emblems.json")
}

impl Store {
    pub fn load() -> Store {
        // A file that doesn't read is left as it is, and a notice says so: sessions are
        // remembered by how they look, so their emblems aren't given out again over it.
        let kept = crate::store::load_whole(&path(), "the sessions' emblems");
        Store { kept, unread: crate::store::unread(&path()), ..Default::default() }
    }

    /// What the session shows when emblems are `kind`: its own, or a helper's, the emblem of the
    /// session it works for, unless it was given one of its own by hand. None until it has one.
    pub fn emblem_of(&self, s: &Session, kind: EmblemKind) -> Option<Emblem> {
        if let Some(given) = self.given(&s.key) {
            return given.shown();
        }
        let parent = s.helper.as_ref().and_then(|h| h.parent.as_deref());
        self.kept.get(parent.unwrap_or(&s.key))?.shown(kind)
    }

    /// The emblem a session was given by hand, if it was (`give`).
    pub fn given(&self, key: &str) -> Option<&Given> {
        self.kept.get(key)?.given.as_ref()
    }

    /// Gives a session an emblem by hand, or with none puts back the one Codealong gives it: what
    /// it was picked or drawn before, or once it's current, one picked or drawn as any session's
    /// is. False when that changes nothing.
    pub fn give(&mut self, key: &str, given: Option<Given>, now: i64) -> bool {
        if given.is_none() && self.given(key).is_none() {
            return false;
        }
        let m = self.kept.entry(key.to_string()).or_default();
        (m.given, m.seen_at) = (given, now);
        self.failed.remove(key);
        self.dirty = true;
        true
    }

    /// Notes the sessions this Mac's board lists as still around, whatever kind is on: `look` sees
    /// only those a decision model or the account that draws may read, or none with emblems off,
    /// and one given an emblem by hand keeps it while it's listed.
    pub fn listed<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>, now: i64) {
        for k in keys {
            self.seen(k, now);
        }
    }

    /// What a bot and its sessions show: its picture where it asked for one and has it, with its
    /// emoji for a window that can't load it, else its emoji; none when it has neither, its
    /// sessions then showing their own.
    pub fn of_bot(&self, bot: &crate::bots::Bot) -> Option<Emblem> {
        let emoji = Some(bot.emoji.trim()).filter(|e| !e.is_empty()).map(str::to_string);
        let picture = bot.drawn.and_then(|_| self.kept.get(&bot_key(&bot.id))?.picture.clone());
        (emoji.is_some() || picture.is_some()).then(|| Emblem { emoji, picture, name: bot.name.clone() })
    }

    /// The bots, each with its sessions, those of one with a face showing it in place of their own
    /// (`look` gives them none). Says which want a picture drawn, by key: those asked for one that
    /// have none drawn since, and that haven't failed lately.
    pub fn bots(&mut self, bots: &[Botted], now: i64) -> Vec<String> {
        self.bot_of.clear();
        let mut wanting = Vec::new();
        for b in bots {
            let key = bot_key(b.id);
            self.seen(&key, now);
            if b.face {
                self.bot_of.extend(b.sessions.iter().map(|s| (s.clone(), key.clone())));
            }
            let Some(asked) = b.draw else { continue };
            let has = self.kept.get(&key).is_some_and(|m| m.picture.is_some() && m.drawn_at.unwrap_or(0) >= asked);
            if !has && self.failed.get(&key).is_none_or(|at| now - at > RETRY_MS) {
                wanting.push(key);
            }
        }
        wanting
    }

    /// What a schedule shows, as a session of it would.
    pub fn of_schedule(&self, id: &str, kind: EmblemKind) -> Option<Emblem> {
        self.kept.get(&schedule_key(id))?.shown(kind)
    }

    /// What a schedule's sessions show, for your other machines (`SharedSchedule::emblem`).
    pub fn shared(&self, id: &str) -> Option<Value> {
        let kept = self.kept.get(&schedule_key(id)).filter(|m| m.emoji.is_some() || m.picture.is_some())?;
        serde_json::to_value(Kept { seen_at: 0, ..kept.clone() }).ok()
    }

    /// What your other machines keep of the schedules you share, by id, so you show one emblem:
    /// what this Mac hasn't got and, where each picked before hearing of the other's, the lesser,
    /// which is the same on every machine in whatever order they hear. A picture counts once it's
    /// here (`here`; runner.rs `fetch_pictures` has it fetched), so whatever asks this Mac for it,
    /// from a window to your iPhone, finds it.
    pub fn heard<'a>(&mut self, theirs: impl IntoIterator<Item = (&'a str, Kept)>, here: impl Fn(&str) -> bool, now: i64) {
        self.coming.clear();
        for (id, theirs) in theirs {
            let key = schedule_key(id);
            let mine = self.kept.get(&key);
            let emoji = theirs.emoji.filter(|e| mine.and_then(|m| m.emoji.as_ref()).is_none_or(|mine| e < mine));
            let picture = theirs.picture.filter(|p| mine.and_then(|m| m.picture.as_ref()).is_none_or(|mine| p < mine));
            let (picture, coming): (Option<String>, bool) = match picture {
                Some(p) if here(&p) => (Some(p), false),
                Some(_) => (None, true),
                None => (None, false),
            };
            if coming {
                self.coming.insert(key.clone());
            }
            if emoji.is_none() && picture.is_none() {
                continue;
            }
            let m = self.kept.entry(key).or_default();
            if emoji.is_some() {
                m.emoji = emoji;
            }
            if picture.is_some() {
                m.picture = picture;
                m.drawn = theirs.drawn;
            }
            m.seen_at = now;
            self.dirty = true;
        }
    }

    /// Each schedule's sessions take what it has, in place of what they were given, and wait for
    /// what it hasn't yet: those its runs name, and those that took from it before (`Kept::schedule`),
    /// whose runs it no longer keeps. Sessions of one this Mac won't ask for (`Scheduled::asks`:
    /// finished, say) that has none keep to their own. True when a session took something, for
    /// the board to show.
    pub fn inherit(&mut self, schedules: &[Scheduled], now: i64) -> bool {
        self.schedule_of.clear();
        self.schedules.clear();
        for sch in schedules {
            let key = schedule_key(sch.id);
            self.seen(&key, now);
            self.schedules.push((key.clone(), sch.project.to_string(), sch.asks));
            if sch.asks || self.kept.contains_key(&key) {
                self.schedule_of.extend(sch.sessions.iter().map(|s| (s.clone(), key.clone())));
            }
        }
        for (session, m) in &self.kept {
            if let Some(key) = &m.schedule {
                self.schedule_of.entry(session.clone()).or_insert_with(|| key.clone());
            }
        }
        let changes: Vec<(String, Kept, bool)> = self
            .schedule_of
            .iter()
            .filter_map(|(session, key)| {
                let (from, had) = (self.kept.get(key)?, self.kept.get(session));
                // One given by hand keeps it.
                if had.is_some_and(|m| m.given.is_some()) {
                    return None;
                }
                let shown = had.is_some_and(|m| m.shows_as(from));
                let noted = had.is_some_and(|m| m.schedule.as_ref() == Some(key));
                // One no longer on the board isn't made to look seen by taking it.
                (!shown || !noted).then(|| (session.clone(), Kept { seen_at: had.map_or(now, |m| m.seen_at), schedule: Some(key.clone()), ..from.clone() }, !shown))
            })
            .collect();
        let took = changes.iter().any(|(.., shows)| *shows);
        self.dirty |= !changes.is_empty();
        self.kept.extend(changes.into_iter().map(|(session, kept, _)| (session, kept)));
        took
    }

    /// What the other current sessions of the session's project show, by name. A schedule is set
    /// apart from the other schedules too, which their view lists together, and not from its own
    /// sessions, whatever they were given before it had one.
    /// A bot is set apart from the other bots, which the Bots view lists together.
    pub fn taken(&self, key: &str, kind: EmblemKind) -> Vec<String> {
        let keys: Vec<&String> = if key.starts_with(BOT) {
            self.kept.keys().filter(|k| k.starts_with(BOT) && k.as_str() != key).collect()
        } else {
            let Some(project) = self.projects.get(key) else { return Vec::new() };
            let schedule = key.starts_with(SCHEDULE);
            self.projects
                .iter()
                .filter(|(k, p)| k.as_str() != key && (*p == project || (schedule && k.starts_with(SCHEDULE))) && self.schedule_of.get(k.as_str()).is_none_or(|of| of != key))
                .map(|(k, _)| k)
                .collect()
        };
        let mut names: Vec<String> = keys
            .into_iter()
            .filter_map(|k| self.kept.get(k))
            .filter_map(|m| match (&m.given, kind) {
                (_, EmblemKind::Off) => None,
                (Some(g), EmblemKind::Emoji) => g.emoji.as_deref().and_then(emoji_of_glyph).map(|e| e.0.to_string()),
                (Some(g), EmblemKind::Drawn) => g.picture.as_ref().map(|_| g.name.clone()),
                (None, EmblemKind::Emoji) => m.emoji.clone(),
                (None, EmblemKind::Drawn) => m.drawn.clone(),
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Looks over the board's sessions, each with its project, and says which want an emblem of
    /// `kind`, by key, the newest first: current ones with a prompt and an emblem of their own,
    /// not given one yet, and not failed lately, after the schedules that want one (`inherit`
    /// says which), which sessions wait on. Each session once, however many lanes list it.
    pub fn look<'a>(&mut self, sessions: impl IntoIterator<Item = (&'a str, &'a Session)>, kind: EmblemKind, now: i64) -> Vec<String> {
        let (emoji, drawn) = self.look_by_kind(sessions.into_iter().map(|(p, s)| (p, s, kind)), |_| kind, now);
        match kind {
            EmblemKind::Emoji => emoji,
            EmblemKind::Drawn => drawn,
            EmblemKind::Off => Vec::new(),
        }
    }

    /// `look` when sessions and schedules may each want a different emblem kind (a boundary with
    /// `emblems = "emoji"` alongside drawn sessions, or `emblems = "none"`): returns `(wanting_emoji,
    /// wanting_drawn)`, schedules before sessions, newest sessions first.
    pub fn look_by_kind<'a>(&mut self, sessions: impl IntoIterator<Item = (&'a str, &'a Session, EmblemKind)>, schedule_kind: impl Fn(&str) -> EmblemKind, now: i64) -> (Vec<String>, Vec<String>) {
        let wants = |k: &str, kind: EmblemKind, kept: &HashMap<String, Kept>, failed: &HashMap<String, i64>| {
            kind != EmblemKind::Off && !kept.get(k).is_some_and(|m| m.has(kind)) && failed.get(k).is_none_or(|at| now - at > RETRY_MS)
        };
        let mut by_key: HashMap<&str, (&str, &Session, EmblemKind)> = HashMap::new();
        for (project, s, kind) in sessions {
            by_key.entry(s.key.as_str()).or_insert((project, s, kind));
        }
        self.projects = by_key.iter().filter(|(_, (_, s, _))| current(s, now)).map(|(k, (p, _, _))| (k.to_string(), p.to_string())).collect();
        self.projects.extend(self.schedules.iter().map(|(k, p, _)| (k.clone(), p.clone())));
        for k in by_key.keys() {
            self.seen(k, now);
        }
        let mut keys: Vec<(&str, EmblemKind)> = by_key
            .iter()
            .filter(|(k, (_, s, kind))| current(s, now) && has_own(s) && about(s).is_some() && !self.schedule_of.contains_key(**k) && !self.bot_of.contains_key(**k) && wants(k, *kind, &self.kept, &self.failed))
            .map(|(k, (_, _, kind))| (*k, *kind))
            .collect();
        keys.sort_by_key(|(k, _)| (std::cmp::Reverse(by_key[k].1.last_prompt_at.max(by_key[k].1.started_at.unwrap_or(0))), *k));
        let (mut emoji, mut drawn) = (Vec::new(), Vec::new());
        for (k, _, asks) in &self.schedules {
            if !*asks {
                continue;
            }
            let kind = schedule_kind(k);
            if kind == EmblemKind::Drawn && self.coming.contains(k) {
                continue;
            }
            if !wants(k, kind, &self.kept, &self.failed) {
                continue;
            }
            match kind {
                EmblemKind::Emoji => emoji.push(k.clone()),
                EmblemKind::Drawn => drawn.push(k.clone()),
                EmblemKind::Off => {}
            }
        }
        for (k, kind) in keys {
            match kind {
                EmblemKind::Emoji => emoji.push(k.to_string()),
                EmblemKind::Drawn => drawn.push(k.to_string()),
                EmblemKind::Off => {}
            }
        }
        (emoji, drawn)
    }

    /// Jev's ranking for a session's emoji: it gets the one `pick_emoji` picks. False when Jev
    /// named none it knows.
    pub fn answered_emoji(&mut self, key: &str, ranking: &[(String, f64)], now: i64) -> bool {
        let Some(name) = pick_emoji(ranking, &self.taken(key, EmblemKind::Emoji)) else {
            self.failed(key, now);
            return false;
        };
        self.failed.remove(key);
        let m = self.kept.entry(key.to_string()).or_default();
        m.emoji = Some(name.to_string());
        m.seen_at = now;
        self.dirty = true;
        true
    }

    /// A drawing starts for `key`.
    pub fn start_drawing(&mut self, key: String, now: i64) {
        (self.drawing, self.drawing_since) = (Some(key), Some(now));
    }

    /// A session's picture is drawn: the kept image's name, and what it shows. It's of what the
    /// session (or bot) was as it started, so one asked for since is drawn again (`bots`).
    /// One picked or given since it started (`chosen`, a bot's picture from a file) stays.
    pub fn drawn(&mut self, key: &str, picture: String, name: String, now: i64) {
        let since = self.drawing_since.filter(|_| self.drawing.as_deref() == Some(key)).unwrap_or(now);
        (self.drawing, self.drawing_since) = (None, None);
        self.draw_failed = None;
        self.failed.remove(key);
        let m = self.kept.entry(key.to_string()).or_default();
        if m.drawn_at.is_some_and(|at| at > since) {
            return;
        }
        m.picture = Some(picture);
        m.drawn = Some(name);
        m.drawn_at = Some(since);
        m.seen_at = now;
        self.dirty = true;
    }

    /// A picture you picked for a bot in its settings is its face (`DrawnFace`): as one drawn for
    /// it, now, leaving whatever's being drawn for another to finish.
    pub fn chosen(&mut self, key: &str, face: DrawnFace, now: i64) {
        self.failed.remove(key);
        let m = self.kept.entry(key.to_string()).or_default();
        (m.picture, m.drawn, m.drawn_at, m.seen_at) = (Some(face.picture), Some(face.name), Some(now), now);
        self.dirty = true;
    }

    pub fn failed(&mut self, key: &str, now: i64) {
        self.failed.insert(key.to_string(), now);
    }

    /// A session's picture couldn't be drawn: neither it nor another is drawn for a while.
    pub fn draw_failed(&mut self, key: &str, now: i64) {
        (self.drawing, self.drawing_since) = (None, None);
        self.draw_failed = Some(now);
        self.failed(key, now);
    }

    /// Whether a drawing can start: none is under way, and none failed lately.
    pub fn can_draw(&self, now: i64) -> bool {
        self.drawing.is_none() && self.draw_failed.is_none_or(|at| now - at > RETRY_MS)
    }

    /// The kept pictures, as text refers to kept images (`images/<name>`), so they aren't
    /// cleared as unused (`attachments::collect_garbage`). None while emblems.json is one that
    /// didn't read, whose pictures can't be told from unused ones.
    pub fn pictures(&self) -> Option<Vec<String>> {
        let pictures = |m: &'_ Kept| [m.picture.clone(), m.given.as_ref().and_then(|g| g.picture.clone())];
        (!self.unread).then(|| self.kept.values().flat_map(pictures).flatten().map(|p| format!("{}{p}", crate::attachments::IMAGES)).collect())
    }

    /// Drops what `save` doesn't keep: emblems of sessions not seen for a month, and those that
    /// show nothing.
    fn prune(&mut self, now: i64) {
        self.kept.retain(|_, m| now - m.seen_at < KEEP_MS && (m.emoji.is_some() || m.picture.is_some() || m.given.is_some()));
    }

    /// Notes that a session with an emblem is still around.
    fn seen(&mut self, key: &str, now: i64) {
        if let Some(m) = self.kept.get_mut(key) {
            // Written at most once a day per session: this runs on every publish.
            if now - m.seen_at > DAY_MS {
                m.seen_at = now;
                self.dirty = true;
            }
        }
    }

    /// Writes emblems.json when something changed, dropping emblems of sessions not seen for a
    /// month and those from before that show nothing.
    pub fn save(&mut self, now: i64) {
        if !self.dirty {
            return;
        }
        self.prune(now);
        self.dirty = false;
        // Not over a file that didn't read: save_whole leaves it and its notice says why.
        let _ = crate::store::save_whole(&path(), &self.kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Harness, Helper};

    const NOW: i64 = 40 * DAY_MS;

    fn session(id: &str, prompt: &str) -> Session {
        Session {
            title: prompt.into(),
            first_prompt: Some(prompt.into()),
            started_at: Some(NOW - 3_600_000),
            last_activity: NOW - 60_000,
            last_prompt_at: NOW - 600_000,
            ..Session::new(Harness::Claude, "claude", id)
        }
    }

    fn ranked(names: &[(&str, f64)]) -> Vec<(String, f64)> {
        names.iter().map(|(n, p)| (n.to_string(), *p)).collect()
    }

    /// Every emoji has a name of its own, an emoji and what it stands for, and Jev's limit of
    /// 255 options holds.
    #[test]
    fn the_emoji_are_named_once_each() {
        let names: std::collections::HashSet<&str> = EMOJI.iter().map(|e| e.0).collect();
        assert_eq!(names.len(), EMOJI.len(), "an emoji named twice");
        let emoji: std::collections::HashSet<&str> = EMOJI.iter().map(|e| e.1).collect();
        assert_eq!(emoji.len(), EMOJI.len(), "an emoji listed twice");
        assert!(EMOJI.len() <= 255);
        assert!(EMOJI.iter().all(|(n, e, about)| !n.is_empty() && !e.is_empty() && about.ends_with('.')));
    }

    /// The likeliest emoji no session beside it shows, among those nearly as likely; else the
    /// likeliest, rather than one that doesn't fit.
    #[test]
    fn picks_the_likeliest_emoji_nobody_beside_it_shows() {
        let ranking = ranked(&[("bug", 0.6), ("ladybug", 0.3), ("fire", 0.05)]);
        assert_eq!(pick_emoji(&ranking, &[]), Some("bug"));
        assert_eq!(pick_emoji(&ranking, &["bug".into()]), Some("ladybug"));
        assert_eq!(pick_emoji(&ranking, &["bug".into(), "ladybug".into()]), Some("bug"), "fire is too unlikely to stand in");
        assert_eq!(pick_emoji(&ranked(&[("not-an-emoji", 0.9), ("crab", 0.1)]), &[]), Some("crab"));
        assert_eq!(pick_emoji(&ranked(&[("not-an-emoji", 0.9)]), &[]), None);
    }

    #[test]
    fn asks_one_choice_over_the_emoji() {
        let s = session("a", "Make the settings dialog look right in dark mode");
        let body = emoji_request(&s, "jev-latest");
        assert_eq!(body["state"]["first prompt"], "Make the settings dialog look right in dark mode");
        assert_eq!(body["questions"]["emoji"]["type"], "choice");
        assert_eq!(body["questions"]["emoji"]["criteria"].as_object().unwrap().len(), EMOJI.len());
        // Where a harness keeps only the latest prompt (OpenCode), that's what it goes by.
        let latest = Session { first_prompt: None, last_prompt: Some("Speed up the search index".into()), ..session("oc", "x") };
        let body = emoji_request(&latest, "m");
        assert_eq!(body["state"]["latest prompt"], "Speed up the search index");
        assert!(body["state"].get("first prompt").is_none());
    }

    /// Current sessions with a prompt and an emblem of their own, newest first; not ones quiet
    /// for days, archived, sent nothing yet, run by nobody, or helping another session.
    #[test]
    fn looks_for_the_sessions_that_want_one() {
        let mut store = Store::default();
        let a = session("a", "Fix the flaky login test");
        let b = Session { last_prompt_at: NOW - 60_000, ..session("b", "Dark mode for the settings") };
        let old = Session { last_activity: NOW - 3 * DAY_MS, ..session("old", "Old work") };
        let archived = Session { archived: true, ..session("arch", "Archived work") };
        let empty = Session { first_prompt: None, title: "Codex thread".into(), ..session("empty12", "") };
        let headless = Session { headless: true, ..session("run", "Summarize the logs") };
        let helper = Session { helper: Some(Helper { parent: Some(a.key.clone()), ..Default::default() }), ..session("help", "Review the login fix") };
        let review = Session { helper: Some(Helper { pr: Some("acme/app#7".into()), ..Default::default() }), ..session("rev", "Review PR 7") };
        let board = [("A", &a), ("A", &b), ("A", &old), ("A", &archived), ("A", &empty), ("A", &headless), ("A", &helper), ("A", &review), ("B", &a)];
        assert_eq!(store.look(board, EmblemKind::Emoji, NOW), vec![b.key.clone(), a.key.clone(), review.key.clone()]);
        // Given one, a session isn't asked about again; another kind asks again.
        assert!(store.answered_emoji(&a.key, &ranked(&[("bug", 0.9)]), NOW));
        assert_eq!(store.look(board, EmblemKind::Emoji, NOW), vec![b.key.clone(), review.key.clone()]);
        assert_eq!(store.look(board, EmblemKind::Drawn, NOW), vec![b.key.clone(), a.key.clone(), review.key.clone()]);
        // A failed one waits.
        store.failed(&b.key, NOW);
        assert_eq!(store.look(board, EmblemKind::Emoji, NOW + 60_000), vec![review.key.clone()]);
        assert_eq!(store.look(board, EmblemKind::Emoji, NOW + RETRY_MS + 1).len(), 2);
    }

    /// A session shows what it was given for the kind that's on, a drawn one its emoji until its
    /// picture comes, and a helper the emblem of the session it works for.
    #[test]
    fn shows_what_it_was_given() {
        let mut store = Store::default();
        let a = session("a", "Fix the flaky login test");
        let helper = Session { helper: Some(Helper { parent: Some(a.key.clone()), ..Default::default() }), ..session("help", "Review it") };
        store.look([("A", &a), ("A", &helper)], EmblemKind::Emoji, NOW);
        assert_eq!(store.emblem_of(&a, EmblemKind::Emoji), None);
        store.answered_emoji(&a.key, &ranked(&[("test-tube", 0.7)]), NOW);
        let emoji = Emblem { emoji: Some("🧪".into()), picture: None, name: "test tube".into() };
        assert_eq!(store.emblem_of(&a, EmblemKind::Emoji), Some(emoji.clone()));
        assert_eq!(store.emblem_of(&a, EmblemKind::Drawn), Some(emoji.clone()), "its emoji until it's drawn");
        assert_eq!(store.emblem_of(&helper, EmblemKind::Emoji), Some(emoji));
        assert_eq!(store.emblem_of(&a, EmblemKind::Off), None);
        store.drawing = Some(a.key.clone());
        store.drawn(&a.key, "0123456789abcdef.png".into(), "beaker".into(), NOW);
        // With its emoji, for when the picture doesn't load.
        let picture = Emblem { emoji: Some("🧪".into()), picture: Some("0123456789abcdef.png".into()), name: "beaker".into() };
        assert_eq!(store.emblem_of(&a, EmblemKind::Drawn), Some(picture.clone()));
        assert_eq!(store.emblem_of(&helper, EmblemKind::Drawn), Some(picture));
        assert_eq!(store.emblem_of(&a, EmblemKind::Emoji).and_then(|e| e.emoji).as_deref(), Some("🧪"));
        assert!(store.drawing.is_none());
        // One drawn with no emoji is the picture alone.
        let b = session("b", "Draw it");
        store.drawn(&b.key, "b.png".into(), "kite".into(), NOW);
        assert_eq!(store.emblem_of(&b, EmblemKind::Drawn), Some(Emblem { emoji: None, picture: Some("b.png".into()), name: "kite".into() }));
        let mut pictures = store.pictures().unwrap();
        pictures.sort();
        assert_eq!(pictures, vec!["images/0123456789abcdef.png".to_string(), "images/b.png".to_string()]);
        // From an emblems.json that didn't read, no picture can be told from an unused one.
        store.unread = true;
        assert_eq!(store.pictures(), None);
    }

    /// A schedule that wants an emblem comes before the sessions; its sessions wait for it rather
    /// than being given their own, then take it in place of any they had, and a helper of one
    /// shows it too. One this Mac won't ask for, with none, leaves its sessions to their own.
    #[test]
    fn a_schedules_sessions_show_its_emblem() {
        let mut store = Store::default();
        let run = session("run", "Triage the logs");
        let older = Session { last_activity: NOW - 3 * DAY_MS, ..session("older", "Triage the logs") };
        let helper = Session { helper: Some(Helper { parent: Some(run.key.clone()), ..Default::default() }), ..session("help", "Check it") };
        let other = session("other", "Other work");
        let board = [("A", &run), ("A", &older), ("A", &helper), ("A", &other)];
        store.answered_emoji(&older.key, &ranked(&[("owl", 0.9)]), NOW);
        let scheduled = |asks| vec![Scheduled { id: "s-1", project: "A", sessions: vec![run.key.clone(), older.key.clone()], asks }];
        assert!(!store.inherit(&scheduled(true), NOW), "nothing to take yet");
        let key = schedule_key("s-1");
        assert_eq!(store.look(board, EmblemKind::Emoji, NOW), vec![key.clone(), other.key.clone()], "the schedule first, and not its sessions");
        assert!(store.answered_emoji(&key, &ranked(&[("scroll", 0.9)]), NOW));
        assert!(store.inherit(&scheduled(true), NOW), "they take it");
        let scroll = Some("📜".to_string());
        assert_eq!(store.emblem_of(&run, EmblemKind::Emoji).and_then(|e| e.emoji), scroll);
        assert_eq!(store.emblem_of(&older, EmblemKind::Emoji).and_then(|e| e.emoji), scroll, "in place of the one it had");
        assert_eq!(store.emblem_of(&helper, EmblemKind::Emoji).and_then(|e| e.emoji), scroll);
        assert_eq!(store.of_schedule("s-1", EmblemKind::Emoji).and_then(|e| e.emoji), scroll);
        assert!(!store.inherit(&scheduled(true), NOW + 1), "and have it from then on");
        // Drawn: the schedule is drawn once, its sessions showing its emoji until then.
        assert_eq!(store.look(board, EmblemKind::Drawn, NOW), vec![key.clone(), other.key.clone()]);
        store.drawn(&key, "scroll.png".into(), "scroll".into(), NOW);
        assert!(store.inherit(&scheduled(true), NOW));
        assert_eq!(store.emblem_of(&run, EmblemKind::Drawn).and_then(|e| e.picture).as_deref(), Some("scroll.png"));
        // It's kept for the session once the schedule is gone, and its run forgotten.
        assert!(!store.inherit(&[], NOW));
        assert_eq!(store.emblem_of(&run, EmblemKind::Drawn).and_then(|e| e.picture).as_deref(), Some("scroll.png"));
        // Its run gone from what the schedule keeps, a session still doesn't ask for its own, when
        // another kind is turned on, say.
        let mut rolled = Store::default();
        rolled.answered_emoji(&schedule_key("s-3"), &ranked(&[("scroll", 0.9)]), NOW);
        rolled.inherit(&[Scheduled { id: "s-3", project: "A", sessions: vec![run.key.clone()], asks: true }], NOW);
        rolled.inherit(&[Scheduled { id: "s-3", project: "A", sessions: Vec::new(), asks: false }], NOW);
        assert!(!rolled.look([("A", &run)], EmblemKind::Drawn, NOW).contains(&run.key));
        // And takes what the schedule is drawn, or given, after that.
        rolled.drawn(&schedule_key("s-3"), "scroll.png".into(), "scroll".into(), NOW);
        assert!(rolled.inherit(&[], NOW));
        assert_eq!(rolled.emblem_of(&run, EmblemKind::Drawn).and_then(|e| e.picture).as_deref(), Some("scroll.png"));
        // One that happened to have what the schedule has is its session all the same.
        let mut same = Store::default();
        same.answered_emoji(&run.key, &ranked(&[("scroll", 0.9)]), NOW);
        same.answered_emoji(&schedule_key("s-3"), &ranked(&[("scroll", 0.9)]), NOW);
        assert!(!same.inherit(&[Scheduled { id: "s-3", project: "A", sessions: vec![run.key.clone()], asks: true }], NOW), "it shows nothing new");
        assert!(!same.inherit(&[], NOW));
        assert!(!same.look([("A", &run)], EmblemKind::Drawn, NOW).contains(&run.key));
        // A finished schedule with none: its sessions are as any others.
        let mut none = Store::default();
        assert!(!none.inherit(&[Scheduled { id: "s-2", project: "A", sessions: vec![run.key.clone()], asks: false }], NOW));
        assert_eq!(none.look([("A", &run)], EmblemKind::Emoji, NOW), vec![run.key.clone()]);
    }

    /// A picture drawn in Bot settings and picked is its face once it's saved: kept as one drawn
    /// for it now, so it isn't drawn again for what was asked before, with whatever is being
    /// drawn for another left to finish. Its prompt says what you asked for first, a robot where
    /// that doesn't say otherwise.
    #[test]
    fn a_picture_picked_in_bot_settings_is_its_face_and_isnt_drawn_again() {
        let mut store = Store::default();
        let key = bot_key("b-1");
        store.start_drawing("claude:claude:other".into(), NOW - 50);
        let bot = crate::bots::Bot { id: "b-1".into(), name: "Security".into(), drawn: Some(NOW - 20), ..Default::default() };
        store.chosen(&key, DrawnFace { picture: "abc.png".into(), name: "shield robot".into(), asked: None }, NOW);
        assert_eq!(store.of_bot(&bot).and_then(|e| e.picture), Some("abc.png".to_string()));
        assert!(store.bots(&[Botted { id: "b-1", sessions: vec![], face: true, draw: bot.drawn }], NOW).is_empty(), "drawn since it was asked for");
        assert!(!store.can_draw(NOW), "the other drawing goes on");
        let asked = bot_face_prompt(&bot, &["a drone".into()], "", Some("  a red shield with eyes  "));
        assert!(asked.contains("“a red shield with eyes”") && asked.contains("a robot where they don't say otherwise") && asked.contains("The other bots are a drone"), "{asked}");
        assert!(!bot_face_prompt(&bot, &[], "", Some(" ")).contains("asks for this"));
    }

    /// A bot's face is its picture once drawn, its emoji until then; it's drawn when asked for and
    /// again when asked for another, set apart from the other bots, and its sessions get none of
    /// their own while it has a face.
    #[test]
    fn a_bots_face_is_drawn_when_asked_for_and_shows_in_place_of_its_sessions_own() {
        let mut store = Store::default();
        let run = session("run", "Look over the alerts");
        let other = session("other", "Other work");
        let board = [("A", &run), ("A", &other)];
        let mut bot = crate::bots::Bot { id: "b-1".into(), name: "Security".into(), emoji: "🛡️".into(), ..Default::default() };
        let botted = |face, draw| vec![Botted { id: "b-1", sessions: vec![run.key.clone()], face, draw }];
        let key = bot_key("b-1");
        // An emoji alone: nothing to draw, and its session shows the bot's emoji, not one of its own.
        assert!(store.bots(&botted(true, None), NOW).is_empty());
        assert_eq!(store.look(board, EmblemKind::Drawn, NOW), vec![other.key.clone()]);
        assert_eq!(store.of_bot(&bot), Some(Emblem { emoji: Some("🛡️".into()), picture: None, name: "Security".into() }));
        // Asked for a picture: drawn first, whatever kind is on, its emoji showing until then.
        bot.drawn = Some(NOW - 10);
        assert_eq!(store.bots(&botted(true, bot.drawn), NOW), vec![key.clone()]);
        assert_eq!(store.of_bot(&bot).and_then(|e| e.picture), None);
        store.drawn(&key, "shield.png".into(), "shield".into(), NOW);
        assert!(store.bots(&botted(true, bot.drawn), NOW).is_empty(), "drawn since it was asked for");
        assert_eq!(store.of_bot(&bot), Some(Emblem { emoji: Some("🛡️".into()), picture: Some("shield.png".into()), name: "Security".into() }));
        // Asked for another: drawn again, the one it has showing meanwhile.
        bot.drawn = Some(NOW + 10);
        assert_eq!(store.bots(&botted(true, bot.drawn), NOW + 20), vec![key.clone()]);
        assert_eq!(store.of_bot(&bot).and_then(|e| e.picture).as_deref(), Some("shield.png"));
        // Asked for again while that drawing is under way: it's of the bot as it was when it
        // started, so the next is drawn too.
        store.start_drawing(key.clone(), NOW + 20);
        bot.drawn = Some(NOW + 30);
        store.drawn(&key, "lock.png".into(), "lock".into(), NOW + 40);
        assert_eq!(store.bots(&botted(true, bot.drawn), NOW + 50), vec![key.clone()]);
        store.start_drawing(key.clone(), NOW + 50);
        store.drawn(&key, "key.png".into(), "key".into(), NOW + 60);
        assert!(store.bots(&botted(true, bot.drawn), NOW + 70).is_empty());
        // Set apart from the other bots' pictures, not the sessions'.
        store.drawn(&bot_key("b-2"), "owl.png".into(), "owl".into(), NOW);
        store.drawn(&other.key, "crab.png".into(), "crab".into(), NOW);
        assert_eq!(store.taken(&key, EmblemKind::Drawn), ["owl"]);
        // Back to its emoji: the picture isn't shown, nor drawn again.
        bot.drawn = None;
        assert!(store.bots(&botted(true, None), NOW + 30).is_empty());
        assert_eq!(store.of_bot(&bot).and_then(|e| e.picture), None);
        // A bot with no face leaves its sessions to their own.
        bot.emoji = String::new();
        assert!(store.bots(&botted(false, None), NOW + 30).is_empty());
        assert_eq!(store.of_bot(&bot), None);
        assert!(store.look(board, EmblemKind::Drawn, NOW + 30).contains(&run.key));
    }

    /// A bot's face is drawn as a robot standing for what it looks after, set apart from the other
    /// bots, in the style emblems are drawn in; its emoji is asked for by what it looks after, those
    /// the other bots wear offered last.
    #[test]
    fn a_bots_face_is_drawn_as_a_robot_and_its_emoji_picked_for_what_it_looks_after() {
        let bot = crate::bots::Bot { name: "Release captain".into(), prompt: "Draft release notes from merged PRs.".into(), ..Default::default() };
        let p = draw_prompt(&bot, &["owl robot".into()], "Pixel art.");
        assert!(p.contains("Draw a robot") && p.contains("“Release captain”") && p.contains("Draft release notes") && p.contains("owl robot") && p.contains("How to draw it: Pixel art."), "{p}");
        assert!(!p.contains("coding session"), "{p}");
        let session = draw_prompt(&session("s", "Fix the build"), &[], "");
        assert!(!session.contains("robot"), "a session's is still a thing: {session}");
        let body = emoji_request(&bot, "m");
        assert_eq!(body["state"]["bot's name"], "Release captain");
        assert!(body["questions"]["emoji"]["instructions"].as_str().is_some_and(|i| i.contains("bot")));
        assert_eq!(ranked_for_bot(&ranked(&[("rocket", 0.6), ("scroll", 0.3), ("nonsense", 0.1)]), &["🚀".into()]), ["📜", "🚀"]);
    }

    /// A schedule's emblem is picked from its name and prompt, as a session's from its title and
    /// first prompt, set apart from the other schedules and its project's other sessions, and not
    /// from what its own sessions were given before it had one.
    #[test]
    fn picks_a_schedules_emblem_from_its_name_and_prompt() {
        let s = Schedule { id: "s-1".into(), name: " Morning queue ".into(), run: crate::schedules::Run { prompt: "Order the open PRs".into(), ..Default::default() }, ..Default::default() };
        let body = emoji_request(&s, "m");
        assert_eq!((body["state"]["session title"].as_str(), body["state"]["first prompt"].as_str()), (Some("Morning queue"), Some("Order the open PRs")));
        assert!(draw_prompt(&s, &[], "").contains("“Morning queue”. It was asked: “Order the open PRs”"));
        let mut store = Store::default();
        let (own, beside, elsewhere) = (session("own", "Order them"), session("beside", "Other"), session("far", "Far"));
        for (k, name) in [(&own.key, "owl"), (&beside.key, "bug"), (&elsewhere.key, "crab"), (&schedule_key("s-2"), "fox"), (&schedule_key("s-3"), "cat")] {
            store.answered_emoji(k, &ranked(&[(name, 0.9)]), NOW);
        }
        store.inherit(&[Scheduled { id: "s-1", project: "A", sessions: vec![own.key.clone()], asks: true }, Scheduled { id: "s-2", project: "B", sessions: vec![], asks: true }, Scheduled { id: "s-3", project: "A", sessions: vec![], asks: true }], NOW);
        store.look([("A", &own), ("A", &beside), ("B", &elsewhere)], EmblemKind::Emoji, NOW);
        assert_eq!(store.taken(&schedule_key("s-1"), EmblemKind::Emoji), ["bug", "cat", "fox"]);
        assert_eq!(store.taken(&beside.key, EmblemKind::Emoji), ["cat", "owl"], "a session is set apart from a schedule of its project");
    }

    /// Your machines come to one emblem for a schedule they share, in whatever order they hear:
    /// a machine takes what it hasn't got, the lesser where both picked. A picture counts once
    /// it's here; until then the schedule's left alone, for it's on its way.
    #[test]
    fn machines_come_to_one_emblem_for_a_schedule_they_share() {
        let kept = |emoji: Option<&str>, picture: Option<&str>| Kept { emoji: emoji.map(String::from), picture: picture.map(String::from), drawn: picture.map(|_| "kite".to_string()), ..Default::default() };
        let (mut a, mut b) = (Store::default(), Store::default());
        let key = schedule_key("s-1");
        a.kept.insert(key.clone(), kept(Some("owl"), Some("1.png")));
        b.kept.insert(key.clone(), kept(Some("bug"), Some("2.png")));
        let (from_a, from_b) = (serde_json::from_value::<Kept>(a.shared("s-1").unwrap()).unwrap(), serde_json::from_value::<Kept>(b.shared("s-1").unwrap()).unwrap());
        a.heard([("s-1", from_b)], |_| true, NOW);
        b.heard([("s-1", from_a.clone())], |_| true, NOW);
        let shows = |s: &Store| (s.kept[&key].emoji.clone(), s.kept[&key].picture.clone());
        assert_eq!(shows(&a), (Some("bug".to_string()), Some("1.png".to_string())));
        assert_eq!(shows(&a), shows(&b));
        // A machine with nothing, the picture not here yet: the emoji now, and it waits for the
        // picture rather than drawing one.
        let mut c = Store::default();
        let run = session("run", "Triage");
        let scheduled = [Scheduled { id: "s-1", project: "A", sessions: vec![run.key.clone()], asks: true }];
        c.heard([("s-1", from_a.clone())], |_| false, NOW);
        assert_eq!((c.kept[&key].emoji.as_deref(), c.kept[&key].picture.as_deref()), (Some("owl"), None));
        c.inherit(&scheduled, NOW);
        assert_eq!(c.look([("A", &run)], EmblemKind::Drawn, NOW), Vec::<String>::new());
        // Where emoji are on, a picture on its way is no reason to go without one.
        let mut emoji = Store::default();
        emoji.heard([("s-1", kept(None, Some("1.png")))], |_| false, NOW);
        emoji.inherit(&scheduled, NOW);
        assert_eq!(emoji.look([("A", &run)], EmblemKind::Emoji, NOW), vec![key.clone()]);
        // Once it's here, it's taken, and its sessions show it.
        c.heard([("s-1", from_a.clone())], |_| true, NOW);
        assert!(c.inherit(&scheduled, NOW));
        assert_eq!(c.emblem_of(&run, EmblemKind::Drawn).and_then(|e| e.picture).as_deref(), Some("1.png"));
        // No word of it from a machine that's around any more, and it's this Mac's to draw.
        let mut d = Store::default();
        d.heard([("s-1", from_a)], |_| false, NOW);
        d.heard([], |_| false, NOW);
        d.inherit(&scheduled, NOW);
        assert_eq!(d.look([("A", &run)], EmblemKind::Drawn, NOW), vec![key.clone()]);
        // Nothing heard of leaves nothing behind, and nothing to pass on.
        let mut e = Store::default();
        e.heard([("s-1", Kept::default())], |_| true, NOW);
        assert!(e.kept.is_empty() && e.shared("s-1").is_none());
    }

    /// What the sessions beside one show is what its project's other current sessions show.
    #[test]
    fn sets_a_session_apart_from_its_projects() {
        let mut store = Store::default();
        let (a, b, c) = (session("a", "Fix the login"), session("b", "Fix the logout"), session("c", "Other work"));
        store.look([("A", &a), ("A", &b), ("B", &c)], EmblemKind::Emoji, NOW);
        store.answered_emoji(&a.key, &ranked(&[("bug", 0.6), ("ladybug", 0.4)]), NOW);
        store.answered_emoji(&c.key, &ranked(&[("ladybug", 0.9)]), NOW);
        assert_eq!(store.taken(&b.key, EmblemKind::Emoji), vec!["bug".to_string()]);
        store.answered_emoji(&b.key, &ranked(&[("bug", 0.6), ("ladybug", 0.4)]), NOW);
        assert_eq!(store.kept[&b.key].emoji.as_deref(), Some("ladybug"), "another project's ladybug doesn't count");
        // Drawn ones go by what each picture shows.
        store.drawn(&a.key, "a.png".into(), "padlock".into(), NOW);
        assert_eq!(store.taken(&b.key, EmblemKind::Drawn), vec!["padlock".to_string()]);
    }

    /// One drawing at a time, and none for a while after one failed.
    #[test]
    fn draws_one_at_a_time_and_waits_after_a_failure() {
        let mut store = Store::default();
        assert!(store.can_draw(NOW));
        store.drawing = Some("a".into());
        assert!(!store.can_draw(NOW));
        store.draw_failed("a", NOW);
        assert!(!store.can_draw(NOW + 60_000));
        assert!(store.can_draw(NOW + RETRY_MS + 1));
    }

    #[test]
    fn asks_for_one_thing_set_apart_from_the_sessions_beside_it() {
        let s = Session { color: Some("cyan".into()), ..session("a", "Make the threads view faster") };
        let p = draw_prompt(&s, &["dinosaur".into(), "spool".into()], "");
        assert!(p.contains("“Make the threads view faster”"), "{p}");
        assert!(!p.contains("It was asked"), "the prompt is its title: said once");
        assert!(p.contains("show dinosaur and spool, so pick something else"), "{p}");
        assert!(p.contains("Make it mostly cyan."), "{p}");
        assert!(p.contains(&format!("How to draw it: {DRAWN_STYLE}")), "{p}");
        let p = draw_prompt(&Session { title: "threads view".into(), color: None, ..s }, &[], "  Pixel art on a 16 by 16 grid.  ");
        assert!(p.contains("It was asked: “Make the threads view faster”") && p.contains("How to draw it: Pixel art on a 16 by 16 grid.\n"), "{p}");
        assert!(!p.contains("beside it show") && !p.contains("mostly"), "{p}");
    }

    #[test]
    fn names_the_thing_from_the_answer() {
        assert_eq!(name_of("Cactus"), "Cactus");
        assert_eq!(name_of("I drew it.\n\n**“Spool of thread.”**\n"), "Spool of thread");
        assert_eq!(name_of("  "), "picture");
    }

    /// A test picture: `w` by `h` white, with a red square from (x0, y0) to (x1, y1).
    fn picture(w: u32, h: u32, square: (u32, u32, u32, u32)) -> Vec<u8> {
        let (x0, y0, x1, y1) = square;
        let px: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| if x >= x0 && x < x1 && y >= y0 && y < y1 { [200, 20, 20] } else { [255, 255, 255] })).collect();
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        writer.write_image_data(&px).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn project_icons_fit_the_whole_image_and_keep_white_artwork_and_transparency() {
        let mark = encode(&[255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 20, 90, 200, 128], 2).unwrap();
        let (w, h, px) = decode(&project_png(&mark).unwrap()).unwrap();
        assert_eq!((w, h), (64, 64));
        assert_eq!(&px[..4], &[255; 4]);
        assert_eq!(px[w * 4 - 1], 0);
        assert_eq!(&px[px.len() - 4..], &[20, 90, 200, 128]);
        let (_, _, px) = decode(&project_png(&picture(128, 64, (0, 0, 8, 64))).unwrap()).unwrap();
        assert_eq!(px[3], 0, "room above a wide picture");
        assert_eq!(&px[w * 32 * 4..][..4], &[200, 20, 20, 255], "keeps the left edge");
        assert!(project_png(b"not a picture").is_err());
        assert!(project_prompt("   ").is_err());
        let prompt = project_prompt("a green fir").unwrap();
        assert!(prompt.contains("a green fir") && prompt.contains("plain white background"));
    }

    /// The white around the thing goes clear, the picture is cut to the thing and made small.
    #[test]
    fn shrinks_a_drawing_to_the_thing_on_clear() {
        let small = shrink(&picture(400, 300, (100, 50, 300, 250)), PICTURE_PX).unwrap();
        let (w, h, px) = decode(&small).unwrap();
        assert_eq!((w, h), (PICTURE_PX, PICTURE_PX));
        let at = |x: usize, y: usize| &px[(y * w + x) * 4..(y * w + x) * 4 + 4];
        assert_eq!(at(0, 0)[3], 0, "the corner is clear");
        assert_eq!(at(PICTURE_PX / 2, PICTURE_PX / 2), &[200, 20, 20, 255], "the middle is the thing");
        // The thing fills the square but for the room left round it.
        let opaque = (0..PICTURE_PX).filter(|x| at(*x, PICTURE_PX / 2)[3] == 255).count();
        assert!((52..=60).contains(&opaque), "{opaque} of {PICTURE_PX} across");
        // A picture whose edge is mostly drawn on keeps its background, and its whole square.
        let full = shrink(&picture(100, 100, (0, 0, 100, 70)), PICTURE_PX).unwrap();
        let (_, _, px) = decode(&full).unwrap();
        assert_eq!(&px[px.len() - 4..], &[255, 255, 255, 255]);
        assert!(shrink(b"not a png", PICTURE_PX).is_err());
        // A bot's face is kept bigger, for the desktop: the same thing, at `FACE_PX`.
        let face = shrink(&picture(400, 300, (100, 50, 300, 250)), side_of(&bot_key("b-1"))).unwrap();
        let (w, h, px) = decode(&face).unwrap();
        assert_eq!((w, h), (FACE_PX, FACE_PX));
        assert_eq!(&px[(FACE_PX / 2 * w + FACE_PX / 2) * 4..][..4], &[200, 20, 20, 255], "the middle is the thing");
        assert_eq!(px[3], 0, "the corner is clear");
        assert_eq!(side_of(&schedule_key("s-1")), PICTURE_PX);
        assert_eq!(side_of("claude:claude:abc"), PICTURE_PX);
    }

    /// One given by hand shows whatever kind is on, emblems off too; nothing picked, drawn or taken
    /// from a schedule after replaces it, and it's put back to what Codealong gave it. A helper
    /// shows its session's unless it was given its own.
    #[test]
    fn an_emblem_given_by_hand_shows_and_stays_until_its_put_back() {
        let mut store = Store::default();
        let a = session("a", "Fix the flaky login test");
        let helper = Session { helper: Some(Helper { parent: Some(a.key.clone()), ..Default::default() }), ..session("help", "Review it") };
        let board = [("A", &a), ("A", &helper)];
        store.answered_emoji(&a.key, &ranked(&[("test-tube", 0.9)]), NOW);
        let parrot = Given { emoji: Some("🦜".into()), name: String::new(), ..Default::default() };
        assert!(store.give(&a.key, Some(parrot.clone()), NOW));
        let shown = parrot.shown();
        for kind in [EmblemKind::Emoji, EmblemKind::Drawn, EmblemKind::Off] {
            assert_eq!(store.emblem_of(&a, kind), shown, "{kind:?}");
            assert_eq!(store.emblem_of(&helper, kind), shown, "a helper shows its session's: {kind:?}");
        }
        // Nothing's asked or drawn for it, and what comes anyway stays behind it.
        assert!(!store.look(board, EmblemKind::Drawn, NOW).contains(&a.key));
        store.answered_emoji(&a.key, &ranked(&[("bug", 0.9)]), NOW);
        store.drawn(&a.key, "beaker.png".into(), "beaker".into(), NOW);
        assert_eq!(store.emblem_of(&a, EmblemKind::Drawn), shown);
        // Nor does a schedule's take its place.
        store.answered_emoji(&schedule_key("s-1"), &ranked(&[("scroll", 0.9)]), NOW);
        assert!(!store.inherit(&[Scheduled { id: "s-1", project: "A", sessions: vec![a.key.clone()], asks: true }], NOW));
        assert_eq!(store.emblem_of(&a, EmblemKind::Emoji), shown);
        // Its neighbours are set apart from what it shows.
        store.look([("A", &a), ("A", &session("b", "Other"))], EmblemKind::Drawn, NOW);
        let shield = Given { picture: Some("shield.png".into()), name: "shield".into(), asked: Some("a red shield with eyes".into()), ..Default::default() };
        store.give(&a.key, Some(shield.clone()), NOW);
        assert_eq!(store.taken(&session("b", "Other").key, EmblemKind::Drawn), ["shield"]);
        assert!(store.pictures().unwrap().contains(&"images/shield.png".to_string()), "kept while it's shown");
        // A helper given its own shows it.
        let octopus = Given { emoji: Some("🐙".into()), name: "octopus".into(), ..Default::default() };
        store.give(&helper.key, Some(octopus.clone()), NOW);
        assert_eq!(store.emblem_of(&helper, EmblemKind::Emoji), octopus.shown());
        assert_eq!(store.given(&a.key).and_then(|g| g.asked.as_deref()), Some("a red shield with eyes"));
        // Put back: what Codealong gave it, and with nothing given, nothing to put back.
        assert!(store.give(&a.key, None, NOW));
        assert_eq!(store.emblem_of(&a, EmblemKind::Drawn).and_then(|e| e.picture).as_deref(), Some("beaker.png"));
        assert_eq!(store.emblem_of(&a, EmblemKind::Off), None);
        assert!(!store.give(&a.key, None, NOW));
        assert!(!store.give("claude:claude:none", None, NOW) && !store.kept.contains_key("claude:claude:none"));
        // One never given anything else asks for one once it's put back.
        let c = session("c", "Third");
        store.give(&c.key, Some(parrot), NOW);
        assert!(!store.look([("A", &c)], EmblemKind::Emoji, NOW).contains(&c.key));
        store.give(&c.key, None, NOW);
        assert!(store.look([("A", &c)], EmblemKind::Emoji, NOW).contains(&c.key));
    }

    /// One given by hand stays while its session is listed, though nothing looks at it (no
    /// decision model for its project, or emblems off); one no longer listed goes after a month.
    #[test]
    fn an_emblem_given_by_hand_stays_while_its_session_is_listed() {
        let mut store = Store::default();
        let parrot = Given { emoji: Some("🦩".into()), ..Default::default() };
        store.give("claude:claude:listed", Some(parrot.clone()), NOW);
        store.give("claude:claude:gone", Some(parrot), NOW);
        let later = NOW + KEEP_MS + DAY_MS;
        for at in (NOW..=later).step_by(DAY_MS as usize * 2) {
            store.listed(["claude:claude:listed"], at);
        }
        store.prune(later);
        assert!(store.given("claude:claude:listed").is_some());
        assert!(store.given("claude:claude:gone").is_none());
    }

    /// A picture picked for a bot while one was being drawn for it stays, and the drawing that
    /// started before it is let go; one that started after it is its face.
    #[test]
    fn a_face_picked_while_one_is_drawn_stays() {
        let mut store = Store::default();
        let key = bot_key("b-1");
        store.start_drawing(key.clone(), NOW);
        store.chosen(&key, DrawnFace { picture: "kite.png".into(), name: "kite".into(), asked: None }, NOW + 10);
        store.drawn(&key, "robot.png".into(), "robot".into(), NOW + 60);
        assert_eq!(store.kept[&key].picture.as_deref(), Some("kite.png"));
        assert_eq!(store.kept[&key].drawn_at, Some(NOW + 10));
        assert!(store.can_draw(NOW + 61), "what was being drawn is over");
        store.start_drawing(key.clone(), NOW + 100);
        store.drawn(&key, "robot.png".into(), "robot".into(), NOW + 160);
        assert_eq!(store.kept[&key].picture.as_deref(), Some("robot.png"));
    }

    /// Any one emoji, with what joins or varies it; never two, words, or a shortcode.
    #[test]
    fn takes_any_one_emoji() {
        for one in ["🦜", " 🛡️ ", "🛡", "👍🏽", "👩‍👩‍👧", "🇯🇵", "#️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "❤️", "🧑🏽‍🚀"] {
            assert_eq!(one_emoji(one).ok().as_deref(), Some(one.trim()), "{one}");
        }
        for not in ["", "  ", "abc", "🦜🦜", "🦜 bird", ":shield:", "🇯", "#", "a🦜"] {
            assert!(one_emoji(not).is_err(), "{not}");
        }
        assert_eq!(emoji_name("🦖"), "t rex");
        assert_eq!(emoji_name("🛡"), "shield", "with or without its variation selector");
        assert_eq!(emoji_name("🦩"), "", "not one of the list's");
    }

    /// A picture asked for in words is drawn as they say, from them and the session's title alone;
    /// a bot's, as the words it was last drawn as where none are given.
    #[test]
    fn draws_what_its_asked_in_words() {
        let s = session("a", "Speed up the search index");
        let p = draw_prompt(Subject::from(&s).asked(Some("  a red shield with eyes ")), &[], "");
        assert!(p.contains("“a red shield with eyes”") && p.contains("“Speed up the search index”"), "{p}");
        assert!(!p.contains("It was asked"), "the words and its title, not its prompt: {p}");
        assert!(!draw_prompt(Subject::from(&s).asked(Some(" ")), &[], "").contains("asked for in words"));
        let bot = crate::bots::Bot { name: "Kestrel".into(), prompt: "Watch the builds.".into(), drawn: Some(1), drawn_as: Some("a hawk made of gears".into()), ..Default::default() };
        assert!(draw_prompt(&bot, &[], "").contains("“a hawk made of gears”"), "drawn again as before");
        assert!(bot_face_prompt(&bot, &[], "", None).contains("“a hawk made of gears”"));
        assert!(bot_face_prompt(&bot, &[], "", Some("an owl")).contains("“an owl”") && !bot_face_prompt(&bot, &[], "", Some("an owl")).contains("gears"));
        assert_eq!(bot_face_words(&bot, Some(" ")).as_deref(), Some("a hawk made of gears"));
        assert_eq!(bot_face_words(&bot, Some("an owl")).as_deref(), Some("an owl"));
    }

    /// `w` by `h` of one color, with no white or clear about it: a photo.
    fn photo(w: u32, h: u32) -> Vec<u8> {
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [20, 90, 200] } else { [30, 160, 60] }).collect();
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        writer.write_image_data(&px).unwrap();
        writer.finish().unwrap();
        out
    }

    /// A picture given from a file is made an emblem: one on white cut to the thing on clear, a
    /// photo that isn't square cut to its middle square rather than shrunk into clear bands.
    #[test]
    fn makes_a_given_picture_an_emblem() {
        let (w, h, px) = decode(&given_picture(&photo(300, 100), PICTURE_PX).unwrap()).unwrap();
        assert_eq!((w, h), (PICTURE_PX, PICTURE_PX));
        assert!(px.chunks_exact(4).all(|p| p[3] == 255), "no clear bands");
        let at = |x: usize| &px[(PICTURE_PX / 2 * w + x) * 4..(PICTURE_PX / 2 * w + x) * 4 + 3];
        assert_eq!((at(2), at(PICTURE_PX - 3)), (&[20u8, 90, 200][..], &[30u8, 160, 60][..]), "its middle, both halves");
        let (_, _, px) = decode(&given_picture(&picture(400, 300, (100, 50, 300, 250)), PICTURE_PX).unwrap()).unwrap();
        assert_eq!(px[3], 0, "the white round it made clear");
        assert!(given_picture(b"not a picture", PICTURE_PX).is_err());
    }

    /// A picture file is read whole only when it's one Codealong reads and not too big, and a
    /// picture another device sends only as a small PNG.
    #[test]
    fn refuses_what_isnt_a_picture_it_reads() {
        let dir = std::env::temp_dir().join(format!("codealong-emblem-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let said = |p: &Path| picture_file(p, PICTURE_PX).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(said(&dir.join("none.png")).contains("There's no file"));
        assert!(said(&dir).contains("is a folder"));
        std::fs::write(dir.join("notes.txt"), "hello").unwrap();
        assert!(said(&dir.join("notes.txt")).contains("isn't a picture Codealong reads"));
        let big = std::fs::File::create(dir.join("big.png")).unwrap();
        big.set_len(GIVEN_MAX_BYTES + 1).unwrap();
        assert!(said(&dir.join("big.png")).contains("over 20 MB"));
        std::fs::write(dir.join("ok.png"), picture(120, 80, (10, 10, 60, 60))).unwrap();
        assert_eq!(decode(&picture_file(&dir.join("ok.png"), PICTURE_PX).unwrap()).unwrap().0, PICTURE_PX);
        let _ = std::fs::remove_dir_all(&dir);
        // What another device sends: a PNG, small, never another format, nor a big one.
        assert!(keep_given(&vec![0x89; GIVEN_PNG_MAX + 1]).unwrap_err().to_string().contains("too big"));
        assert!(keep_given(b"\xff\xd8\xff\xe0 a jpeg").unwrap_err().to_string().contains("comes as a PNG"));
        assert!(keep_given(&photo(300, 300)).unwrap_err().to_string().contains("at most 256 a side"));
        // A bot's face given from a file is kept at its size, as it came, not made an emblem's.
        let made = |n: usize| decode(&given_small(&given_picture(&picture(400, 300, (100, 50, 300, 250)), n).unwrap()).unwrap()).unwrap().0;
        assert_eq!(made(FACE_PX), FACE_PX);
        assert_eq!(made(PICTURE_PX), PICTURE_PX);
        // Any other size is made an emblem.
        assert_eq!(decode(&given_small(&picture(120, 80, (10, 10, 60, 60))).unwrap()).unwrap().0, PICTURE_PX);
    }

    /// emblems.json from before, icons on colors, reads: as nothing to show, given again.
    #[test]
    fn reads_emblems_kept_before() {
        let kept: HashMap<String, Kept> = serde_json::from_str(r#"{"k":{"color":"teal","accent":"blue","light":3,"palette":2,"icon":"bug","seenAt":1}}"#).unwrap();
        assert_eq!(kept["k"], Kept { seen_at: 1, ..Default::default() });
        assert_eq!(kept["k"].shown(EmblemKind::Emoji), None);
    }

    /// An account whose harness has no pictures is told so, in the words its adapter used to
    /// say it with, and nothing is drawn.
    #[test]
    fn an_account_that_cant_draw_says_so() {
        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: "~/.cursor".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cwd = std::env::temp_dir().join(format!("codealong-emblem-cant-{}", std::process::id()));
        let said = draw(&account, &cwd, "a dinosaur", PICTURE_PX).unwrap_err().to_string();
        let _ = std::fs::remove_dir_all(&cwd);
        assert_eq!(said, "Cursor can't draw pictures.");
    }

    /// Draws one emblem with this Mac's Codex account (`~/.codex`), for real: it spends an image
    /// turn of that account's usage, so it runs only when asked
    /// (`cargo test draws_with_codex -- --ignored --nocapture`), and leaves the emblem in the
    /// temp folder to look at.
    #[test]
    #[ignore]
    fn draws_with_codex() {
        let account = AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let s = Session { first_prompt: Some("Add 30 minutes and next Monday to the snooze menu".into()), ..session("x", "Snooze duration options") };
        let cwd = std::env::temp_dir().join("codealong-emblem-drawing");
        std::fs::create_dir_all(&cwd).unwrap();
        let started = std::time::Instant::now();
        let drawn = crate::harness::of(&account).unwrap().pictures().unwrap().draw(&crate::harness::Ctx::of(&account), &cwd, &draw_prompt(&s, &["dinosaur".into()], "")).unwrap();
        let out = cwd.join("emblem.png");
        std::fs::write(&out, shrink(&drawn.image, PICTURE_PX).unwrap()).unwrap();
        println!("Drew “{}” in {:?}: {}", name_of(&drawn.said), started.elapsed(), out.display());
    }

    /// Settings shows the style a picture is drawn in when you've written none.
    #[test]
    fn settings_shows_the_style_it_draws_in() {
        let ui = std::fs::read_to_string(crate::fixtures::manifest_dir().join("../../../src/ui/settings/GeneralPanes.tsx")).unwrap();
        assert!(ui.contains(&format!("const DRAWN_STYLE = '{DRAWN_STYLE}';")), "GeneralPanes.tsx's DRAWN_STYLE differs from emblems.rs's");
    }
}
