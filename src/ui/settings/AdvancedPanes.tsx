// Advanced, Experimental (voice & meetings), and raw config.toml panes for SettingsDialog.

import { useEffect, useRef, useState } from 'react';
import { askForCalendar, hearingStatus, saveConfigText } from '../../api';
import { decisionsOf } from '../../decisions';
import { calendarsByAccount, calendarSays, calendarsOff } from '../../meetings';
import { VIEW_CHORDS } from '../../mainKeys';
import { chordSigns, cmd, keysIn, platform } from '../../platform';
import { errorText } from '../../report';
import type { CalendarStatus, Config, ConfigView, ExperimentalCfg, Profile, VoiceCfg } from '../../types';
import { Button, CheckBox } from '../primitives';
import { ProfileSelect } from '../ProfileSelect';
import { ShortcutField, SHORTCUTS, type PaneProps } from './shared';

/* ---- Advanced ---- */

export function AdvancedPane({ cfg, view, disabled, onSave }: PaneProps & { view: ConfigView }) {
  const dir = view.path.replace(/\/[^/]*$/, '');
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Advanced</h3>
        <p>For finding out what's slow, and where Codealong keeps its files.</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <label className="ca-field ca-settings-check">
          <CheckBox checked={cfg.debug.perf_log} onChange={(on) => void onSave({ ...cfg, debug: { ...cfg.debug, perf_log: on } })} />
          <span>Performance log</span>
          <small>
            Appends timings from the engine and every window to <code className="ca-ic">~/Library/Logs/Codealong/perf.log</code>. Turn it off when you're done: the log grows.
          </small>
        </label>
        <div className="ca-field">
          <span>Files</span>
          <dl className="ca-kv ca-settings-files">
            <dt>Settings</dt>
            <dd className="ca-code">{view.path}</dd>
            <dt>Seen, pinned, archived</dt>
            <dd className="ca-code">{dir}/state.json</dd>
            <dt>Bar, floating or in the notch</dt>
            <dd className="ca-code">{dir}/bar.json</dd>
          </dl>
        </div>
      </fieldset>
    </>
  );
}

/* ---- Experimental ---- */

/** `[experimental]` as a file without the table has it: every experiment off. */
const EXPERIMENTS_OFF: Required<ExperimentalCfg> = { boards: false, voice: false, analytics: false, experiments: false, dashboards: false, queue: false };

/** `[voice]` as a file without the table has it (config.rs `VoiceCfg`). */
export const VOICE_DEFAULT: Required<VoiceCfg> = { locale: '', send_on_release: false, tell_every: 20, meetings: false, meetings_folder: '', meeting_account: '', meeting_model: '', meeting_lead: 1, meeting_countdown: 5, meeting_calendars_off: [] };

/** How long before a meeting starts it's offered, in minutes. */
const MEETING_LEAD: Profile[] = [
  { id: '0', name: 'As it starts' },
  { id: '1', name: 'A minute before' },
  { id: '2', name: '2 minutes before' },
  { id: '5', name: '5 minutes before' },
  { id: '10', name: '10 minutes before' },
];

/** From how long before a meeting starts it's counted down to, in minutes (0: never). */
const MEETING_COUNTDOWN: Profile[] = [
  { id: '0', name: 'Never' },
  { id: '2', name: '2 minutes before' },
  { id: '5', name: '5 minutes before' },
  { id: '10', name: '10 minutes before' },
  { id: '15', name: '15 minutes before' },
  { id: '30', name: '30 minutes before' },
];

/** The two shortcuts held to talk and the one that starts listening, as `SHORTCUTS` has the
 *  others. They're Voice's, so they're set with it, not in General. */
const TALK_SHORTCUTS: typeof SHORTCUTS = [
  {
    which: 'talk',
    key: 'talk',
    title: 'Dictate into what you’re looking at',
    name: 'Shortcut held to dictate',
    called: 'the shortcut held to dictate',
    says: 'Hold it and talk; let go and what you said is typed where your caret is in Codealong: a session’s box, the quick panel, a todo. From another app the quick panel opens to hear it. Nothing is sent until you send it, unless you keep Shift down as you let go there, which starts a session with it at once.',
  },
  {
    which: 'talkorchestrator',
    key: 'talk_orchestrator',
    title: 'Dictate to the bot that keeps watch',
    name: 'Shortcut held to dictate to the bot that keeps watch',
    called: 'the shortcut held to dictate to the bot that keeps watch',
    says: 'Hold it and talk, from any app; let go and what you said is in the box of the bot that keeps watch over All projects (else over a project), with Codealong’s window brought forward on it. Keep Shift down as you let go to send it instead.',
  },
  {
    which: 'listen',
    key: 'listen',
    title: 'Listen now',
    name: 'Shortcut that starts listening',
    called: 'the shortcut that starts listening',
    says: 'Press it from any app as a meeting begins: the quick panel asks what it is, and ⏎ has Codealong hear it from then on, with a session started for it that keeps its notes. A meeting in your calendar or not.',
  },
];

/** The languages offered for what's spoken. macOS has a speech model for each of these on a Mac
 *  that can transcribe at all, downloaded at the first use; another can be written in config.toml. */
const SPOKEN: Profile[] = [
  { id: '', name: 'This Mac’s language' },
  { id: 'en-US', name: 'English (US)' },
  { id: 'en-GB', name: 'English (UK)' },
  { id: 'en-AU', name: 'English (Australia)' },
  { id: 'en-IN', name: 'English (India)' },
  { id: 'es-ES', name: 'Spanish (Spain)' },
  { id: 'es-MX', name: 'Spanish (Mexico)' },
  { id: 'fr-FR', name: 'French' },
  { id: 'de-DE', name: 'German' },
  { id: 'it-IT', name: 'Italian' },
  { id: 'pt-BR', name: 'Portuguese (Brazil)' },
  { id: 'ja-JP', name: 'Japanese' },
  { id: 'ko-KR', name: 'Korean' },
  { id: 'zh-CN', name: 'Chinese (Mandarin, simplified)' },
];

/** How often a listening session can be told what's new, in seconds. */
const TELL_EVERY: Profile[] = [5, 10, 15, 20, 30, 45, 60].map((s) => ({ id: String(s), name: `Every ${s} seconds, at most` }));

export function ExperimentalPane({ cfg, view, disabled, onSave }: PaneProps & { view: ConfigView }) {
  const experimental = { ...EXPERIMENTS_OFF, ...cfg.experimental };
  const voice = { ...VOICE_DEFAULT, ...cfg.voice };
  const setVoice = (next: Partial<VoiceCfg>) => void onSave({ ...cfg, voice: { ...voice, ...next } });
  const shortcut = (key: keyof Config['shortcuts']) => cfg.shortcuts?.[key] ?? view.defaultShortcuts?.[key] ?? '';
  const voiceShortcut = (field: (typeof TALK_SHORTCUTS)[number]) => (
    <div className="ca-field" key={field.which}>
      <span>{field.title}</span>
      <ShortcutField
        which={field.which}
        name={field.name}
        fallback={view.defaultShortcuts?.[field.key] ?? ''}
        value={shortcut(field.key)}
        others={[...SHORTCUTS, ...TALK_SHORTCUTS].filter((o) => o !== field).map((o) => ({ value: shortcut(o.key), name: o.called }))}
        onChange={(keys) => void onSave({ ...cfg, shortcuts: { ...cfg.shortcuts, [field.key]: keys } })}
      />
      <small>{keysIn(typeof field.says === 'string' ? field.says : field.says[platform()])}</small>
    </div>
  );
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Experimental</h3>
        <p>Features still being tried out. Each is off until you turn it on, and may change or go away.</p>
      </div>
      {/* Each experiment is a group of its own, headed by the box that turns it on, with its
          settings under it while it's on. Voice's are split by what you do with it: talk to a
          session, or have one listen to a meeting. */}
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={experimental.boards} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, boards: on } })} />
            <span>Boards</span>
            <small>
              The Board view: a project's work as Kanban columns or laid out on a canvas, and boards of your own for a release or a fix. Add to board in the menus, and <code className="ca-ic">codealong board</code> for agents.
            </small>
          </label>
        </section>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={!!experimental.queue} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, queue: on } })} />
            <span>Queue</span>
            <small>Everything that waits on you as one list in the main window ({chordSigns(VIEW_CHORDS.queue)}), whatever kind it is: the sessions that need you, the PRs to review and to merge, the todos due and the turns that ended, in the order Settings › Queue has them, beside the one you’re on. With Voice on too, Talk goes through it with you out loud, here and on your iPhone.</small>
          </label>
        </section>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={!!experimental.dashboards} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, dashboards: on } })} />
            <span>Dashboards</span>
            <small>
              Pages in a project that your agents, schedules and scripts keep up to date: headline numbers, lists such as obligations or vulnerabilities, what happened lately, and pages they draw themselves. Shown in the Dashboards view, and written with <code className="ca-ic">codealong dashboard</code>.
            </small>
          </label>
        </section>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={experimental.voice} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, voice: on } })} />
            <span>Voice</span>
            <small>
              Dictate by holding a key, talk with a session or a bot hands free (Talk in its menu, or the sound wave in its box), and have a session listen to a meeting: it keeps notes, coaches you as it goes, or files a todo for each thing a customer asks for (Listen now, or Listen… in a session’s menu). Speech is turned into text on this Mac, by macOS 26’s own model, except in Talk, where what you say goes to the voice’s provider (OpenAI, on a ChatGPT plan of yours). Codealong keeps no audio. macOS asks before Codealong may use the microphone or hear what the Mac plays.
            </small>
          </label>
          {experimental.voice && (
            <>
              <label className="ca-field">
                <span>Language spoken</span>
                <ProfileSelect value={voice.locale} profiles={SPOKEN} onChange={(locale) => setVoice({ locale })} />
                <small>One language at a time, as you talk and in meetings. Its speech model is downloaded by macOS the first time it’s used.</small>
              </label>
              <div className="ca-settings-part">
                <h4 className="ca-label">Dictate</h4>
                {TALK_SHORTCUTS.filter((f) => f.which !== 'listen').map(voiceShortcut)}
                <label className="ca-field ca-settings-check">
                  <CheckBox checked={voice.send_on_release} onChange={(on) => setVoice({ send_on_release: on })} />
                  <span>Send what I say to the bot that keeps watch as I let go</span>
                  <small>Without reading it over first, so it goes with a line saying it was dictated and may be misheard. Off, it waits in its box for you to send.</small>
                </label>
              </div>
              <div className="ca-settings-part">
                <h4 className="ca-label">Meetings</h4>
                {TALK_SHORTCUTS.filter((f) => f.which === 'listen').map(voiceShortcut)}
                <label className="ca-field">
                  <span>A session that listens is told what’s new</span>
                  <ProfileSelect value={String(voice.tell_every)} profiles={TELL_EVERY} onChange={(s) => setVoice({ tell_every: Number(s) })} />
                  <small>At a pause in what’s said, and never while its last answer is still being written. Sooner makes a coach quicker and uses more of the account’s plan: each telling is a turn.</small>
                </label>
                <MeetingsFields cfg={cfg} voice={voice} setVoice={setVoice} />
              </div>
            </>
          )}
        </section>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={experimental.analytics} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, analytics: on } })} />
            <span>Analytics</span>
            <small>
              Your part in the work, in the Analytics window: who began each session and each turn of its (you, another agent, Codealong, or the session carrying on by itself) and what that used, and how the sessions you marked done stood: finished, or left asking you something, still working or not landed. Read from the records your harnesses keep on this machine, into Codealong’s ledger; turning it on reads the ones still there. <code className="ca-ic">codealong analytics</code> prints the same.
            </small>
          </label>
          {experimental.analytics && (
            <label className="ca-field ca-settings-check">
              <CheckBox checked={!!cfg.decisions?.prompts} onChange={(on) => void onSave({ ...cfg, decisions: { ...decisionsOf(cfg), prompts: on } })} />
              <span>Have a decision model read what your prompts did</span>
              <small>
                Whether each prompt you typed set out new work, agreed with what the agent had said, steered it, redirected it or asked it something. Sends the prompt and the end of the reply before it to the decision model that may read its session’s project, once per prompt, with its key in Settings › Decisions. Off, only what the records say for sure is counted: the first prompt of a session, an offered answer picked, a suggested reply sent as written.
              </small>
            </label>
          )}
        </section>
        <section className="ca-settings-group">
          <label className="ca-field ca-settings-check ca-settings-experiment">
            <CheckBox checked={experimental.experiments} onChange={(on) => void onSave({ ...cfg, experimental: { ...experimental, experiments: on } })} />
            <span>Experiments</span>
            <small>
              Run pinned agent combinations side-by-side on the same task and base commit, optionally with a local reviewer, a mechanical gate and one blind judge or a panel of them, ranking the results or comparing them in pairs (<code className="ca-ic">codealong exp</code>), and view the leaderboard in the Analytics window.
            </small>
          </label>
        </section>
      </fieldset>
    </>
  );
}

/** Meetings (meetings.rs): the offer to take a meeting's notes as it starts, which is what has
 *  macOS ask for your calendar, with where the calendar stands and what a meeting's session
 *  starts on. Where they're kept and its model are config.toml's (`meetings_folder`,
 *  `meeting_model`). */
function MeetingsFields({ cfg, voice, setVoice }: { cfg: Config; voice: Required<VoiceCfg>; setVoice: (next: Partial<VoiceCfg>) => void }) {
  const [calendar, setCalendar] = useState<CalendarStatus | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // Read as the section shows, without asking anyone anything; asked for as it's turned on.
  useEffect(() => {
    let over = false;
    void hearingStatus().then(
      (h) => !over && setCalendar(h?.calendar ?? null),
      () => {},
    );
    return () => {
      over = true;
    };
  }, [voice.meetings]);
  const ask = () => {
    setFailed(null);
    askForCalendar().then(
      (c) => setCalendar(c),
      (e: unknown) => setFailed(errorText(e)),
    );
  };
  const turn = (on: boolean) => {
    setVoice({ meetings: on });
    // macOS asks once; the answer shows below. Later looks ask nothing.
    if (on) window.setTimeout(ask, 600);
  };
  const accounts: Profile[] = [{ id: '', name: 'Auto' }, ...cfg.accounts.filter((a) => !a.disabled).map((a) => ({ id: a.name, name: a.name }))];
  const says = failed ?? (voice.meetings ? calendarSays(calendar) : '');
  return (
    <>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={voice.meetings} onChange={turn} />
        <span>Offer to take a meeting’s notes as it starts</span>
        <small>
          As a meeting in your calendar is about to start, Codealong asks whether to take its notes. Take notes starts a session that listens to your microphone and what this Mac plays, and keeps the notes and the transcript in a folder of the meeting’s own
          {calendar?.folder ? ` under ${calendar.folder}` : ''}. The calendar is macOS’s own, with whichever accounts you added to this Mac, so there’s nothing to sign in to: macOS asks once whether Codealong may read it.
        </small>
        {says && <small>{says}</small>}
      </label>
      {voice.meetings && calendar?.access === 'unasked' && (
        <div className="ca-field">
          <Button size="sm" onClick={ask}>
            Ask macOS for my calendar
          </Button>
        </div>
      )}
      {voice.meetings && (
        <>
          <label className="ca-field">
            <span>A meeting is offered</span>
            <ProfileSelect value={String(voice.meeting_lead)} profiles={MEETING_LEAD} onChange={(minutes) => setVoice({ meeting_lead: Number(minutes) })} />
            <small>And until ten minutes into it. Events that take the whole day, ones you declined, ones with nobody else in them and no link to a call, and ones longer than four hours are never offered.</small>
          </label>
          <label className="ca-field">
            <span>A countdown shows</span>
            <ProfileSelect value={String(voice.meeting_countdown)} profiles={MEETING_COUNTDOWN} onChange={(minutes) => setVoice({ meeting_countdown: Number(minutes) })} />
            <small>Until it’s offered, the minutes to go show beside the notch’s camera, in the floating bar and on the Meetings button, with no sound; a click on them offers it then. One that starts no earlier than the offer never shows.</small>
          </label>
          {(calendar?.calendars?.length ?? 0) > 0 && (
            <div className="ca-field">
              <span>Calendars</span>
              <div className="ca-settings-calendars">
                {calendarsByAccount(calendar?.calendars ?? []).map((account) => (
                  <div key={account.source} className="ca-settings-calaccount">
                    <small>{account.source || 'On this Mac'}</small>
                    {account.calendars.map((c) => (
                      <label key={c.id} className="ca-settings-cal">
                        <CheckBox checked={!voice.meeting_calendars_off.includes(c.id)} onChange={(counts) => setVoice({ meeting_calendars_off: calendarsOff(voice.meeting_calendars_off, c.id, counts) })} />
                        <span>{c.title}</span>
                      </label>
                    ))}
                  </div>
                ))}
              </div>
              <small>Meetings in a calendar that isn’t ticked aren’t offered.</small>
            </div>
          )}
          <label className="ca-field">
            <span>A meeting’s session starts on</span>
            <ProfileSelect value={voice.meeting_account} profiles={accounts} onChange={(account) => setVoice({ meeting_account: account })} />
            <small>
              Auto picks as the quick panel does. Its model is the account’s own unless config.toml names one (meeting_model): a small one keeps notes well and costs little.
            </small>
          </label>
        </>
      )}
    </>
  );
}

/* ---- config.toml ---- */

/** What you're typing in the config.toml section, and the file it started from. */
export interface FileDraft {
  text: string;
  base: string;
}

interface FilePaneProps {
  view: ConfigView | null;
  draft: FileDraft | null;
  onDraft: (d: FileDraft | null) => void;
  editor: string;
  onOpenConfig: () => void;
  onSaved: () => void;
}

export function FilePane({ view, draft, onDraft, editor, onOpenConfig, onSaved }: FilePaneProps) {
  const onDisk = view?.text ?? '';
  // An untouched editor follows the file; an edited one waits, and says so when the file moved.
  const text = draft?.text ?? onDisk;
  const base = draft?.base ?? onDisk;
  const dirty = text !== base;
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const setText = (t: string) => onDraft(t === onDisk ? null : { text: t, base });

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await saveConfigText(text);
      onDraft(null);
      onSaved();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const revert = () => {
    onDraft(null);
    setError(null);
  };

  return (
    <>
      <div className="ca-settings-intro">
        <h3>config.toml</h3>
        <p>Everything in Settings is in this file, with room for what the form doesn't cover. Codealong watches it and applies what you save.</p>
      </div>
      <div className="ca-settings-filehead">
        <span className="ca-code" title={view?.path}>
          {view?.path ?? ''}
        </span>
        <Button size="sm" icon="external" onClick={onOpenConfig}>
          Open in {editor}
        </Button>
      </div>
      <textarea
        ref={area}
        className="ca-settings-editor"
        value={text}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        aria-label="config.toml"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (cmd(e) && e.key.toLowerCase() === 's') {
            e.preventDefault();
            if (dirty && !busy) void save();
          }
          if (e.key === 'Escape' && dirty) {
            e.preventDefault();
            revert();
          }
        }}
      />
      <div className="ca-acct-actions">
        <Button variant="primary" size="sm" disabled={!dirty || busy} onClick={() => void save()}>
          Save
        </Button>
        <Button variant="ghost" size="sm" disabled={!dirty || busy} onClick={revert}>
          Revert
        </Button>
        {dirty && base !== onDisk && <span className="ca-acct-asof">config.toml changed on disk. Revert to see it.</span>}
        {!dirty && view?.error && <span className="ca-acct-asof">Fix the error and save; the other sections come back.</span>}
      </div>
      {(error ?? view?.error) && (
        <p className="ca-form-error" role="alert">
          {error ?? view?.error}
        </p>
      )}
    </>
  );
}

