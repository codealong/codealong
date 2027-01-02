---
paths:
  - "src-tauri/ear/**"
  - "src-tauri/crates/engine/src/ear.rs"
  - "src-tauri/crates/engine/src/farear.rs"
  - "src-tauri/crates/engine/src/listen.rs"
  - "src-tauri/crates/engine/src/listen/**"
  - "src-tauri/crates/engine/src/echo.rs"
  - "src-tauri/crates/engine/src/meetings.rs"
  - "src-tauri/src/dictation.rs"
  - "src-tauri/crates/engine/src/call.rs"
  - "src-tauri/crates/engine/src/call/**"
  - "src-tauri/crates/engine/src/harness/voices.rs"
  - "src-tauri/crates/engine/src/codex/voice.rs"
  - "src-tauri/src/call.rs"
  - "src/call.ts"
  - "src/ui/Call.tsx"
  - "scripts/ear.sh"
---

# Voice

What macOS's speech recognition and audio capture take and give, as codealong-ear
(`src-tauri/ear/main.swift`) relies on them: from the SDK's own interfaces (Xcode 26.5,
`Speech.framework/Modules/Speech.swiftmodule/*.swiftinterface`, `CoreAudio`'s
`AudioHardwareTapping.h` and `CATapDescription.h`) and runs on this Mac (macOS 26.6.2,
2026-11-09). What was run is marked so; the rest is read, not run, and listed under *Unchecked*.

## Speech

- SpeechAnalyzer and SpeechTranscriber (macOS 26) have a Swift interface only: actors and async
  sequences, nothing Objective-C can call, so objc2 can't reach them. That's why hearing is a
  helper process in Swift, and why the engine needs nothing of Swift to build.
- Run: a recording goes through `SpeechAnalyzer(inputSequence:modules:options:analysisContext:)`
  fed `AnalyzerInput(buffer:)` in the format `SpeechAnalyzer.bestAvailableAudioFormat(
  compatibleWith:)` names, with `reportingOptions: [.volatileResults, .fastResults]`. Results
  come from `transcriber.results`: several that aren't final for a stretch (`isFinal` false, each
  the whole stretch so far, about a second behind the audio), then one that is, punctuated and
  capitalized, and then the next stretch's begin. A stretch is a sentence or so.
- Run: the model loads once for the system, not for the process. The first helper after a while
  took 5.6 s from `start` to ready; one right after took 70 ms. `modelRetention: .lingering`
  asks the system to keep it; `ear::warm` loads it as the app launches. Audio fed before the
  model is ready isn't lost when it's kept and given after (`Pipeline.waiting`): a stop 60 ms
  after a start still transcribed all six seconds of a file.
- Run: `finalizeAndFinishThroughEndOfInput()` after the input sequence ends settles the last
  words in about 60 ms; the results sequence then ends.
- Run: `AssetInventory.status(forModules:)` said not installed for a locale
  `SpeechTranscriber.installedLocales` listed, and `assetInstallationRequest(supporting:)` gave a
  request whose `downloadAndInstall()` returned at once. So "downloading" is said only once that
  has taken a moment (`ready`).
- Run: no authorization prompt for speech recognition itself: SpeechAnalyzer isn't behind
  `SFSpeechRecognizer.requestAuthorization`, and the helper asks for none. Transcribing a file
  needs no permission at all.
- `AnalysisContext.contextualStrings[.general]` takes words the model wouldn't guess (project
  names). "main" was still heard as "Maine" in a text-to-speech sample without them.
- The helper is built with Swift 5's rules (`-swift-version 5`): under Swift 6's, handing an
  `AVAudioPCMBuffer` from an audio thread to the transcriber needs `Sendable` proofs AVFAudio's
  types don't give.

## The microphone and the Mac's audio

- The microphone is `AVAudioEngine`'s input node with a tap. macOS asks through
  `AVCaptureDevice.requestAccess(for: .audio)`; `authorizationStatus` says where it stands without
  asking. The prompt is attributed to the responsible process, which for a helper is whatever
  started it: Codealong's app, or its server (the app's own binary, run by launchd), so the
  usage text is `NSMicrophoneUsageDescription` in `src-tauri/Info.plist`, and a helper started
  from a terminal or an agent's shell asks as that terminal (Run: `status` from an agent's shell
  under Rex said `unasked`, for Rex).
- Under the hardened runtime (a Developer ID build) the microphone also needs the
  `com.apple.security.device.audio-input` entitlement. It's on the app and on the helper, which
  release.sh signs itself after Tauri's build, since the helper isn't Tauri's to bundle.
- What the Mac plays comes from a Core Audio process tap (macOS 14.2): `CATapDescription`
  (`stereoGlobalTapButExcludeProcesses: []` for everything, `stereoMixdownOfProcesses:` for some),
  `AudioHardwareCreateProcessTap`, then a private aggregate device with the tap in its
  `kAudioAggregateDeviceTapListKey`, read with `AudioDeviceCreateIOProcIDWithBlock`. The tap's
  format is `kAudioTapPropertyFormat`. It asks for *System Audio Recording Only* (Privacy &
  Security › Screen & System Audio Recording), with `NSAudioCaptureUsageDescription`; this is not
  Screen Recording, and puts no recording mark on the screen.
- A tap that isn't allowed gives silence, as one is given when nothing plays, and Core Audio
  says nothing of which. The privacy database does: `TCCAccessPreflight("kTCCServiceAudioCapture",
  nil)` in the private `TCC.framework` (found by `dlsym`; 0 allowed, 1 denied, 2 not asked yet),
  answered for the responsible app as the tap is judged, without asking anyone; and
  `TCCAccessRequest(service, nil, block)` puts the prompt up and calls the block with the answer.
  Run (macOS 26.6.2): from a shell under Rex the preflight said 2 for audio capture and for the
  microphone, where `AVCaptureDevice` said not determined, and 0 for screen capture, which Rex
  has; the request for screen capture called its block back with true and showed nothing. The
  helper asks when it's 2, tells the engine what it is as a tap starts and for as long as it
  isn't allowed (`permission`), and makes the tap again once it turns to allowed; `listen.rs` `silent` words what a listening says
  of it, and `codealong listen status` says it (`systemAudio`).
- First real meeting (2026-11-10, a video call, the microphone and the Mac's audio): every line was
  You for a quarter of an hour while the call's app played, and the tap's IO proc was being called all the
  while (a `sample` of the helper), so a tap that gives nothing still hands over buffers, of
  silence. That build couldn't say whether it was allowed.
- Run (2026-11-13, macOS 26.6.2, a Teams call in Chrome, then `say` recordings played aloud
  through a dock's USB output under the server's helper): voice processing on the microphone
  (`AVAudioInputNode.setVoiceProcessingEnabled(true)`, with
  `voiceProcessingOtherAudioDuckingConfiguration` at `.min`) leaves a tap made in the same
  process silent, its levels exactly 0, while macOS's preflight said allowed. The same
  recording was heard as Them with the tap alone, and with the microphone without voice
  processing; with it, neither source wrote a word. On the call it also turned things down: the
  others said the person sounded faint, and both their microphone and what they heard got louder
  the moment the listening stopped. So the helper doesn't use voice processing (main.swift `Mic`),
  and nothing is taken out of the microphone's sound on speakers; the engine leaves its words that
  repeat the Mac's out of the transcript instead (echo.rs `Repeats`). Whether a tap in another process than
  the voice processing stays audible wasn't tried; the turning down rules it out anyway.
- What the microphone writes of the Mac on speakers, two real calls (2026-11-17, Teams, a dock's
  USB speakers): mostly not the others' lines over again but scraps of them, misheard: a few
  words from the end of a sentence, a name or an idiom heard as words that sound like it, words
  run together or split apart, and lines of nothing but punctuation (`.`, `?`). A scrap's line
  starts about when theirs does, give or take a second, and ends with it; but one line started
  twelve seconds before the words it made out, the model's stretch running from a faint sound it
  made nothing of. Words compared as written missed some fifty of them in an hour, which is why
  `Repeats` compares how they sound.
- The camera, run once (2026-11-13, macOS 26.6.2, Teams' Mac app opened while a listening heard
  the microphone and the Mac's audio): Teams showed its camera before joining. The camera went off
  as it joined the call and didn't come back until Teams was quit and opened again, by then with
  the listening stopped. The unified log puts the hang inside Teams: going from its preview to the
  call, its media stack's `AVCaptureSession stopRunning` never finished (no
  `AVCaptureSessionDidStopRunningNotification`, no input cleanup), though the camera daemon had
  stopped the stream. The helper never opened the camera (it was never a `VDCAssistant` client)
  and logged nothing while Teams hung. With the listening still on, Chrome used the same camera,
  switched it off and on in 0.2 s, and stopped it cleanly. The load average was about 800 on 10
  cores, and frames reached Teams up to 0.6 s late (33 ms apart), in the run that worked too. So
  nothing ties it to the helper, though one run can't rule it out; if it's seen again, compare a
  call with and without a listening. What to read: `log show` for `appleh13camerad` (`start
  streaming for client`, `StopStreaming`), `VDCAssistant` (`Client Connect for PID`) and the
  app's own `AVCaptureSession` lines.
- A tap takes the processes it was made with, by their Core Audio object ids
  (`kAudioHardwarePropertyProcessObjectList`, each with `kAudioProcessPropertyPID`,
  `…BundleID`, `…IsRunningInput`, `…IsRunningOutput`). An app's audio often comes from a helper
  of its own (a browser's, and Safari's from a WebKit process not named after it), so the app a
  process's audio counts as is the one macOS holds responsible for it
  (`responsibility_get_pid_responsible_for_pid`, by `dlsym`). Run: the list on this Mac named
  the iOS Simulator as playing and Core Speech as recording.

- Speakers or headphones (echo.rs): what the Mac plays through says only so much.
  `kAudioDevicePropertyTransportType` tells Bluetooth, HDMI, DisplayPort and AirPlay; the Mac's
  own output says which of its two it is in `kAudioDevicePropertyDataSource` on the output scope
  (`hdpn` for the jack); a USB sound card or a dock's jack says nothing of what's plugged into it
  (`outputKind`). Run (2026-11-10): this Mac's output, a dock's Realtek USB2.0 Audio, came out
  unknown. So it's heard instead, from the loudness the helper sends for each source (to five
  places, since the Mac heard through a microphone is down among the thousandths): tried on two
  `say` voices mixed as a call, the microphone's quiet while the Mac was loud came out 21, 5 and
  1.9 times its quiet while the Mac was silent on speakers, and 1.0 to 1.1 on headphones, typing
  throughout included, where a correlation of the two loudnesses didn't tell them apart (your
  own voice is most of what a microphone hears). What the Mac plays through is the default
  output (`kAudioHardwarePropertyDefaultOutputDevice`), not where its alerts go
  (`…DefaultSystemOutputDevice`), which stays put when headphones are picked for the rest. Run
  (2026-11-13): a `say` recording played aloud through the dock's speakers was judged speakers
  within its second play, with the microphone writing it down as You as well as the tap as
  Them; not yet run through a real call's turns.

## Calls

- What Codex's app-server takes and says for a call's voice, and what was tried of it, is in
  `crates/engine/src/codex/voice.rs` (module header). Two calls on 2026-12-25, recorded speech
  through headless Chrome: it began to speak 1.5 to 2.0 s after the speech ended, and went quiet
  within 2 s of being talked over.
- The first call in the app (2026-12-26) had a bot's voice answer a plain question without passing it
  on. Asked “what's going on?” on calls of ours, the voice said it was ChatGPT: it goes by none of
  `prompt`, and passes on by itself only what's about something in particular. Told who it was and
  where things stood as a `developer` item, in five calls it answered every plain question from that
  or passed it on, and passed on what wasn't there. One question it passed on twice (call.rs
  `Talk::passed_on`). `--snapshot --call-plan <session key | bot>` prints what a voice would be told.
- A page in a WKWebView on the app's `tauri://localhost` (macOS 27.2, 2026-12-25, a Swift harness
  with WebKit's mock microphone, `_setMockCaptureDevicesEnabled:`): it's a secure context with
  `navigator.mediaDevices` and `RTCPeerConnection`, its content security policy stops neither, and
  a remote track plays with no click. `getUserMedia` waits for good, asking nobody, while the
  page's `visibilityState` is hidden, as it is with its window off every screen; once it has the
  microphone, putting the window away leaves the call hearing and playing. wry answers WebKit's own
  question (`requestMediaCapturePermission`) with yes where the app sets no handler; macOS's is the
  app's, as hold-to-talk's is.
- A phone's call (codealong-ios, `core/src/line.rs`, 2026-12-26): str0m in Rust and Apple's own Opus
  held one with OpenAI's voice from this Mac, connected 0.25 s after the answer and with no packet
  lost of 1,253 in 25 s. The provider's end is `ice-lite`, on UDP 3478 (and TCP 443, unused). WebKit
  in an iOS app wasn't tried: reports of its microphone behind a locked screen contradict each other.
- A call to a session on another Mac is that Mac's, as a phone's is: it dials with its own Codex account
  on the offer it's handed, and the provider answers whoever's offer that was, so the two needn't be on
  one network. The Mac you're at keeps asking it how the call stands (call/far.rs).
- A talk with the queue (call/queue.rs) was tried on made-up rows with recorded speech (2026-12-27):
  told to pass on every word that does something, the voice did in 12 of 12, 0.8 to 1.9 s after the
  words ended. Its first written word came about 1.4 s after speech began, which is what
  `desk.rs` `SETTLE_MS` waits past an act's time for. Told of a row as a `developer` item in the
  middle of the call, it answered from it. `--snapshot --talk-plan <row> <words>… [--made-up]` prints
  what words would come to, and `--call-plan queue` what its voice is told.
- What others offer (their docs, 2026-12-25), none of it open to another app: the Claude app calls
  one of its sessions (cloud ones on a phone), and Antigravity's voice mode is for the conversation
  it was started in. No link was found that starts any of them, Codex's among them.

## The calendar

- macOS's calendar is read through EventKit (`EKEventStore`), which has whichever accounts the
  person added in System Settings › Internet Accounts (a Google account's calendars come as a
  CalDAV source, named for the account), with no sign-in of ours. It asks with
  `requestFullAccessToEvents` (macOS 14) and `NSCalendarsFullAccessUsageDescription`, and under
  the hardened runtime needs `com.apple.security.personal-information.calendars`;
  `authorizationStatus(for: .event)` says where it stands without asking (`fullAccess`,
  `writeOnly`, which reads nothing, `denied`, `restricted`, `notDetermined`). Like the microphone
  it's asked as whatever started the helper. Run (macOS 26.6.2): from a shell under Rex the
  status was `notDetermined` and the store listed no sources and no calendars, so nothing of the
  calendar is seen before access is given; the Calendar app's own settings (`defaults read
  com.apple.iCal AccountDisplayOrder`) listed 18 accounts on this Mac, which is all a shell can
  say of it.
- An occurrence of an event that repeats has its series' identifiers, so `meetings.rs` tells
  them apart by one with when each starts. An event's link to its call is wherever its calendar
  put it: `url`, `location` or `notes` (`callLink`).
- Someone with several accounts on their Mac is often invited to a meeting at more than one of
  their addresses, and each account's calendar then has the event: seen 2026-11-11, where five
  of the eight meetings in the day ahead were listed two or three times. The copies are
  separate events to EventKit (`calendarItemIdentifier` differs); what they share is
  `calendarItemExternalIdentifier`, the UID their server gave the event, which is what a
  meeting's `id` is made from (`name(of:)` in main.swift) so that the engine counts it once.
- `EKParticipant.isCurrentUser` marks only the address of the account the event is in (Apple's
  header: "whether this participant represents the owner of this account"): in each copy of
  such a meeting the person's other addresses were ordinary guests, and the offer said the
  meeting was with themselves. Nothing public lists the person's addresses, so the engine
  gathers them from the marks themselves, across every event read (ear.rs `meetings`). A
  calendar's or an account's name is no evidence: on this Mac one of five accounts and five of
  eighteen calendars were named for an address, and a calendar someone else shares is named
  for theirs. Not seen: whether an event in a calendar shared by someone marks them or the
  account's owner; were it them, they'd be taken for the person.

## Unchecked

- Not yet run for real (2026-12-25): a call in the app itself, with its microphone and speakers:
  that macOS lets the window have the microphone, that WebKit's echo cancellation keeps the voice
  from hearing itself, what its voice processing does to other apps' sound and to a listening's tap
  (above), and a call while a key is held to talk.

- Not yet run for real (2026-12-27): a talk with the queue in the app, on what really waits.

- The calendar was read for real on 2026-11-10, by the helper under the server once its user
  turned meetings on and answered macOS's prompt: five sources (three CalDAV, which is how
  Google's accounts come, the birthdays and a subscribed one) with eighteen calendars between
  them, and eleven meetings in the day ahead. A meeting was offered for real on 2026-11-11, its
  card under the notch a minute before it started. The same day, with the app built from
  c33d3d1e, the day ahead listed each meeting once and none of the person's own addresses among
  who else is in one, where the build before listed most two or three times: the copies of a
  Google event do share `calendarItemExternalIdentifier`, and each is marked `isCurrentUser`
  at its own account's address. Not yet seen: a meeting taken; and one you declined, which is
  read from the participant `isCurrentUser` marks, then from the addresses of yours in it.

- Not yet run for real (2026-11-11): Listen now, a listening started ahead of its session
  (listen.rs `start_ahead`): that two helpers hearing the microphone at once, the last meeting's
  and the next one's until its session shows, both hear; and how long a session takes to show,
  which is how long the transcript runs before anyone is told of it.
- The microphone ran for real on 2026-11-10, under the server (Codealong Dev was asked and
  allowed), and the tap on 2026-11-13, without voice processing (above). Not yet seen: the
  others on a real call written down as Them; whether making a tap asks the
  person by itself (the helper asks through `TCCAccessRequest` either way); whether a tap made
  before the person said yes hears once they have, or only one made after (the helper makes it
  again, which covers both), and whether coreaudiod needs a new process for it; nor that the
  entitlement is needed on the helper as well as the app, which is why both have it.
- Not yet run: an aggregate device across a change of output (headphones plugged in), sleep and
  wake, and whether a tap's IO proc is called while nothing plays. The helper rebuilds the tap
  when the default output or an app's processes change, and when nothing was handed over for ten
  seconds while something plays; the microphone's engine is made again when it stops, its
  configuration changes, or nothing comes from it for four seconds.
- Not yet run: an Intel Mac, where `SpeechTranscriber.isAvailable` may be false; the helper is
  built for both processors and says it can't transcribe where it can't.
