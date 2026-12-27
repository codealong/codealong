---
paths:
  - "src-tauri/crates/engine/src/jev.rs"
  - "src-tauri/crates/engine/src/decisions.rs"
  - "src-tauri/crates/engine/src/decisions/*.rs"
  - "src-tauri/crates/engine/src/route.rs"
  - "src-tauri/crates/engine/src/todojev.rs"
  - "src-tauri/crates/engine/src/insights.rs"
  - "src-tauri/crates/engine/src/stance.rs"
---

# TypeSafe, and the other decision models

What TypeSafe's Jev takes and what it's good at, moved from CLAUDE.md's Harness facts (from
docs.typesafe.ai, 2026-09-25, and its models and images pages with requests tried here,
2026-10-14). Jev's request is the one every caller writes (jev.rs); OpenAI's Decisions API and
Google's Gemini Decision 1 have adapters that translate it and the answer (decisions/openai.rs,
decisions/gemini.rs: their module headers have what their docs said, read 2026-11-19, and how each
of Jev's question types maps). Neither was asked for real here yet: the wording and cutoffs below
are Jev's, measured on Jev, and `--snapshot --route`, `--routes` and `--stance` with `--decider`
are how another model is tried on the same requests (snapshot.md). Which model a request goes to,
and what text of a request's may go to it, is decisions.rs's (module header).

- The endpoint, the request's body, reading answers and the errors (400, 401, 413, 422, 429,
  529): decisions/typesafe.rs (`endpoint`, `headers`), jev.rs (`body`, `noul`, `choice`,
  `score`) and decisions.rs (`post`, `reply_of`). Questions are
  `choice` (up to 255 options, each described by a string or an object), `score` (2 to 10
  levels), `noul` (yes/no) or, on 1.14 with the images header, `box` (one bounding box); answers
  carry `probabilities` and a `confidence`. A 400's `detail` is `{error_type, message}`.
- Models: `jev-1.14.0` (from 2026-10-14) and `jev-1.13.0`; `jev-latest` is the newest stable one
  (1.13.0 until about 2026-10-21, then 1.14.0), `jev-preview` the newest of any (1.14.0), and
  Codealong's default (codealong-core's `config.rs` `default_jev_model`, asked 2026-10-15). `GET /v1/models`
  lists only those two aliases, not the versions. A reply's `model` names the version that
  answered. 60 days' notice before 1.13 goes, 30 for
  1.14. Both: 64k tokens per request, 32k for the state plus the longest question (262k each
  with `TypeSafe-Danger-Zone-Long-Context: true`, slower and less accurate); $0.042 per million
  input tokens, output free. The state is billed once however many questions there are. A 200's
  `usage` is `{input_tokens, output_tokens}` (a one-question noul: 281 and 20 on 1.14,
  2026-10-16); every answer's goes in the ledger by the feature that asked and the provider and
  model that answered (`decisions::ask`, `ledger::note_jev`), for Settings › Decisions' usage.
- Images: `jev.rs` (`Images`, `fit`, `make_ready`, `MAX_BODY`). A top-level `assets` map, each
  `{type: "image", format: "png"|"jpg", data_base64}` (or a multipart `part`), named by its key
  anywhere in `state`, `instructions` or `criteria`, inside longer strings too; each place a key
  appears is another copy. Every request with one needs `TypeSafe-Danger-Zone-Images: true`
  ("Images are experimental…" 400 without). An asset no text names, a side under 256 or over 1568
  pixels, or fewer than 78,400 pixels is a 400 ("Invalid image request.", "Invalid image
  dimensions.") for the whole request; 413 for size. PNG or JPEG, no animation, EXIF orientation
  not applied, and `sips` neither reports nor applies it either, so Codealong reads it from the
  image's EXIF (a JPEG's APP1, a PNG's eXIf, a WebP's EXIF chunk) and turns the pixels
  (`exif_orientation`, `exif_of`, `upright_steps`, each of the eight checked by corner colors). In one run sips orders a turn and a flip against the command line (`-r 90 -f
  horizontal` flips first) and resamples before it turns, so each turn is a run of its own;
  `-z` then `-p` in one run scales, then pads around the middle. An image cost about a token per 370 pixels on 1.14 (1568 × 958: 3,934 tokens;
  784 × 479: 1,022; 280 × 280: 214). A quick panel request was about 36,000 tokens before images.
- Requests go from the engine itself over connections kept open (decisions.rs `post`, `http`),
  not through curl, since 2026-12-17: a request on an open connection to Gemini had its first
  byte in 30 to 40 ms, on a new one in 100 to 160. jev.rs `MAX_BODY` (8 MiB) is from when curl
  sent them: it took the body on one line of its config (`-K -`), which curl 8.7 caps at 10 MiB.
- It reads instructions literally and is weak at dates, counting and arithmetic, so times go in
  as words and each question asks one plain thing: `jev.rs` and `route.rs` (module headers). The
  blog post for 1.14 says every model does worse on images than on text, and to ask the simplest
  questions about them.
- A search or a message (route.rs `actions`, 1.14, 46 real sessions, 2026-10-21): with `find`
  as "only names or searches for a session … asks for no work", 7 of 17 searches (a session's
  title or words of it, typed to find it; one an exact title, at send 0.65) came back send or
  start. Saying that a search asks and says nothing, and that words of a title are one, read all
  17 as find, and of 22 prompts none as a search under either wording (the misses were sends
  taken for starts and back, close calls both ways). A yes/no question of its own ("only words
  to find a session by?") did worse than the reworded option. With the request's other
  questions in, a two-word chat title still came back send 0.51, find 0.40: route.ts gives the
  other of the two a row.
- Which service a message needs (route.rs `needs_question`, `NEEDS_AT`): asked "what does my email
  say about the launch", "summarize what was said in slack today" and "implement the settings
  screen from the figma design", 1.14 gave the service 0.92 to 0.98; "fix the flaky test" gave
  GitHub 0.63 until "none" said code work needs none, then nothing,
  while "review the open pull requests on github" still gave GitHub 0.71, and "what did we decide
  in yesterday's meeting" gave none with a meeting-notes service offered (2026-10-20). A request
  with it was about 33,000 tokens.
- Lines of sessions' conversations (route.rs `related`, search.rs `related`, 1.14, 2026-10-22):
  prompts that named what was said in a session rather than its title, over 14 days of one
  Mac's sessions. Without lines, Jev put four of five on the right session and one ("Send now on
  a held message killed my running command…") on an unrelated session at 0.40. Matching whole
  sessions by the words they shared put long conversations first (they have every word
  somewhere), and lines from an unrelated one, sharing "since" and "last", took "the schedule
  watch command should say what's new since the last run" from the right session (0.75) to the
  wrong one at 0.65. Matching single messages, leaving out words in more than 5% of the 40,000
  messages and squaring how rare each is, put the held message on the right session at 0.91,
  and the others stayed right (0.98 to 1.00, 0.90 to 0.97, the schedule watch 0.75 to 0.96, 0.94
  to 0.93). A request was 1,000 to
  5,000 tokens more (33,000 to 35,000–38,000); the search took 85 to 410 ms in a debug build.
- Sessions on your other machines (route.rs `on_other_machines`, Gemini Decision 2, 2026-12-16,
  All projects, with a linked Mac mini running 25 sessions): two messages that named sessions
  only the mini had ("how is the multiplayer access plan coming along?", "where did we land on
  done vs archived?") came back start, or find on this machine's session that had talked about
  them, at 0.01 to 0.37, in 18,657 to 19,627 tokens and 580 to 1,064 ms (six requests). Offered
  twelve of the mini's by title and where they work, both went to the mini's session (send 1.00,
  1.00; find 0.98), in 20,112 to 20,324 tokens and 613 to 818 ms (three requests): about 1,000
  tokens more, and no slower that the time could tell.
- How long an answer takes (2026-12-17, the same made-up quick panel request asked ten times
  over, from this Mac): Gemini Decision 2 took about 200 to 300 ms longer than Jev 1.14 at
  every size, and grew less with it (2,700 tokens: p50 520 against Jev's 260; 6,400: 630 against
  310; 14,800: 710 against 600), and from one run to the next its p50 moved from 410 to 760.
  Connecting is the same to both (TLS about 60 ms). The routing log agreed: 720 of Jev's answers,
  p50 380 ms; 19 of Gemini's, p50 635. Two copies at once, the first taken, cut Gemini's slow
  ones, not its usual time (p50 760 to 710, p90 1,090 to 900, worst 1,480 to 1,020): the quick
  panel sends two (decisions.rs `SENT_TWICE`). Google's docs offer no faster tier, caching or
  priority for decision models; the free tier allows 200 requests a minute.
- Which todo a new session is for (todojev.rs `link_request`, 1.14, 2026-11-09): with the session's
  worktree and each todo's in the question, a todo noted in the worktree a session ran in was taken
  for its work when the session said little of its own ("Carry on with this branch": 0.79, a link;
  the first 140 characters of a review's prompt: 0.49), and without them the same sessions were none
  at 0.73 and 0.75, the todo at 0.1 and 0.13. Sessions that said what they were for were their todos
  at 1.0 either way. The ledger's `jev` table (feature `todos`) has an answer 2 ms before such a
  todo's `updatedAt`, within a second of a helper's start.
- The day a reply says its work waits for (insights.rs `waits_question`, `WAITS_UNTIL`, 1.14,
  2026-11-11, 22 made-up replies written as if on a Wednesday, beside the turn's other questions,
  options in the order serde writes them, sorted by key). With options named by weekday alone
  ("monday": "On Monday."), the days said by name read right (nothing in progress until a
  Thursday's steps 0.95, "tomorrow morning" 1.00), and the ones said by date or count
  didn't: "until the 11-14 walkthrough" came back spread over next week, later and Friday,
  "expires on November 16th" as later 0.79, "check back in two days" as Tuesday 0.36. With each
  day's option saying every way it's named ("Friday, in two days, or November 13 (11-13, 11/13,
  the 13th)") and keyed by its date, all three read 0.94 to 1.00, and the rest held: the eight
  replies that waited for a day read 0.71 to 1.00 ("the freeze lasts through Friday … next week"
  the lowest, Friday taking 0.24), and replies that only named a day stayed under: a plan's days
  0.47, a deadline it's working to 0.34, a release it asks a question about 0.27, a day gone by
  0.00 to 0.07. "CI usually takes about 20 minutes" and "opens at 5 PM today" read as today (0.97,
  1.00), which has an option so they don't land on tomorrow. The question took a turn's request
  from 909 input tokens to 1,443.
- What a prompt did with the reply before it (stance.rs `STANCES`, `request`, 1.14, 2026-11-11):
  one choice of five (sets out new work, agrees, steers, redirects, asks), with the end of the
  agent's last reply (1,500 characters) and the prompt (2,000) in the state, tried on one
  machine's newest prompts (`--snapshot --stance`), each read by hand too. A first wording, whose
  `redirects` said "tells it to stop, undo or start over", read "try again" after an error as a
  redirect six times of six (0.64 to 0.74) and a question on a new subject as new work, and
  agreed with the hand on 35 of 50. Saying under `agrees` that carrying on and trying again are
  agreement, under `redirects` only rejecting and replacing ("not to do what it proposed or to
  hold off"), and making `asks` any question, "about its last reply or about anything else",
  agreed on 62 of 70: every "try again" came back agrees (0.79 to 0.94), "continue" 0.94 to
  0.99. The eight: three where the prompt answered an earlier part of a long reply than its end
  (a go-ahead after "Nothing needs you now" read as new work at 0.88, a rewrite asked of
  drafts the end didn't mention at 0.97), three close calls between agreeing and steering (a
  yes that also picks: 0.51 against 0.49), and two questions read as new work. A reply that's
  the harness's own error text isn't given as what the agent said (`claude/turns.rs`), which is
  what made "try again" read against the right reply. A request was 600 to 1,750 tokens, 950 on average: the 130 of both tries came to half a cent.
- Whether a reply asks you something (insights.rs `ENDINGS`, `board::ASKS_YOU`, 2026-12-26, on one
  machine's ended turns, Gemini Decision 2 with Jev 1.16 its fallback). Worded by the question
  ("asks the user a question … or says it still waits for their answer to one it asked before"),
  at 0.7, three kinds of reply were read as asking that didn't stop for an answer: a follow-up
  offered once the work was done ("Want me to fix that too?"), a question still open from an
  earlier turn said again in one a PR's news started, and a helper or a card elsewhere that waited
  on the user. Worded by whether the work stops for the answer, with those three named under
  `offer`, `report` and `handoff`, of 96 replies read by hand the 39 that didn't ask came back asking
  2 times on Gemini (21 before) and 5 on Jev (33), and the 57 that did 49 and 47 (56 before on
  both), at 0.6; at 0.7 as few false and 45 on each. On 557 replies of other sessions, Gemini
  read 58 as asking before and 31 after, 30 of them rightly by hand. The old wording's false
  ones weren't close calls: it gave 11 of Gemini's 0.9 or more, and Jev 25, so no cutoff
  told them apart. Beside it, a yes/no question ("Has the agent stopped in the middle of what the
  user asked for, unable to go on until…") said yes to half the replies that didn't ask on
  Gemini and most on Jev, and helped neither alone nor combined. An example in `blocked` counts: with "plugging something in"
  there, every step of a hardware troubleshooting chat asked you.
- A bot's turn its user didn't start (a schedule's run, a helper's report) mostly ends on what it
  asked them elsewhere ("I've asked you on ask-…"), read as asking at 0.8 to 1.0. It isn't the
  question's to tell: such a turn says nothing to the user (bots/voice.rs), and the engine drops
  that part of its read (insights.rs `unheard`).
