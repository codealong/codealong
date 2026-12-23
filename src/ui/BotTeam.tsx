// A bot and its project's team, on the bot's settings page (BotDialog.tsx). Before it's shared, its
// Team tab says whether teammates can ask your copy, and shares it (`ShareForm`): what everyone's
// copy would be told, with what only fits you pointed out, and which of its notes the team's memory
// starts with. Once it is, Team has who has a copy, and Team memory what they all know; Settings
// starts with the instructions everyone's copy has (`SharedInstructions`), which are everyone's to
// change and each person's to accept.

import { useEffect, useState, type ReactNode } from 'react';
import { fileText, teamBotOp } from '../api';
import { replaceBotPage } from '../botDialog';
import { agoPhrase } from '../format';
import { changes, moveOut, onlyYours, points, refreshTeamBots, standing } from '../teamBots';
import type { Bot, BotItem, BotTeam as Team, TeamBot, TeamBotCopy } from '../types';
import { Button, CheckBox, cx, Dialog, Icon } from './primitives';

/** What you did to a shared bot, said on the page if it fails; the page then shows what came of it. */
function useDoing() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const run = async (what: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    try {
      await what();
      await refreshTeamBots();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, error, run };
}

const Failed = ({ why }: { why: string }) => (why ? <div role="alert" className="ca-form-error">{why}</div> : null);

export function Part({ title, end, children }: { title: string; end?: ReactNode; children: ReactNode }) {
  return (
    <section className="ca-teambot-part">
      <h4 className="ca-label ca-teambot-head"><span>{title}</span>{end}</h4>
      {children}
    </section>
  );
}

const Face = ({ name }: { name: string }) => <span className="ca-teambot-face" aria-hidden="true">{Array.from(name)[0]?.toUpperCase()}</span>;

export interface TeamTabProps {
  bot: BotItem;
  /** The project of the worktree it starts in; none for a chat of its own. */
  project?: string;
  /** That project's team, with your name there; none where it has none to share it with. */
  to?: Team;
  /** The bot as its team shares it, once it does. */
  team?: TeamBot;
  /** Teammates can ask it (BotDialog.tsx `TeamCanAsk`). */
  asks: ReactNode;
  /** Whether it drafts your replies to teammates' agents (BotDialog.tsx `AgentsAsk`), yours to set
   *  on a copy too. */
  drafts: ReactNode;
  /** The page holds what Save would change. */
  unsaved: boolean;
  now: number;
  /** Asks about no longer sharing it (`StopSharing`). */
  onStop: () => void;
}

/** Its Team tab. */
export function BotTeam({ bot, project, to, team, asks, drafts, unsaved, now, onStop }: TeamTabProps) {
  const agents = <Part title="When a teammate’s agent asks you">{drafts}</Part>;
  if (team) return <Copies team={team} now={now} onStop={onStop}>{agents}</Copies>;
  if (bot.shared) return <p className="ca-schedinsp-note">Its team shares it. Reading who has a copy…</p>;
  return (
    <div className="ca-teambot">
      <Part title="Asking your copy">{asks}</Part>
      {agents}
      {/* Another team's form starts afresh: what's written there was for the one before. */}
      {to && project && <ShareForm key={to.room} bot={bot} project={project} to={to} unsaved={unsaved} />}
    </div>
  );
}

/** Its notes' points, for the team's memory to start with: read as the page shows them. */
function usePoints(bot: BotItem): string[] {
  const [found, setFound] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    fileText(bot.notes, false).then(
      (r) => live && setFound(r.kind === 'text' ? points(r.text) : []),
      // No notes yet, or a folder Codealong may not read: there's nothing to offer.
      () => live && setFound([]),
    );
    return () => {
      live = false;
    };
  }, [bot.notes, bot.notesAt]);
  return found;
}

function ShareForm({ bot, project, to, unsaved }: { bot: BotItem; project: string; to: Team; unsaved: boolean }) {
  const [shared, setShared] = useState(bot.prompt);
  const [own, setOwn] = useState('');
  const [picked, setPicked] = useState<string[]>([]);
  const { busy, error, run } = useDoing();
  const notes = usePoints(bot);
  const fits = onlyYours(shared, [to.you]);
  const move = () => {
    const cut = moveOut(shared, fits);
    setShared(cut.shared);
    setOwn([own.trim(), cut.own].filter(Boolean).join('\n'));
  };
  const share = () => run(async () => {
    const saved = await teamBotOp({ op: 'share', bot: bot.id, room: to.room, prompt: shared, own, memory: picked });
    replaceBotPage({ ...bot, ...saved }, 'team');
  });
  return (
    <Part title="Share it with the team">
      <p>Teammates can add a copy that runs on their own computer and accounts. Once it’s shared, their @mentions go to their copy, not yours.</p>
      <div className="ca-teambot-split">
        <div>
          <strong>Shared</strong>
          <ul>
            {['Name and emoji', 'The instructions below', 'The memory you tick'].map((w) => <li key={w}><Icon name="check" size={13} />{w}</li>)}
          </ul>
        </div>
        <div>
          <strong>Stays with you</strong>
          <ul>
            {['Conversation and notes', 'Accounts and permissions', 'Schedules, which keep running here'].map((w) => <li key={w}><Icon name="lock" size={13} />{w}</li>)}
          </ul>
        </div>
      </div>
      <label className="ca-teambot-field">
        <strong>Instructions for everyone</strong>
        <textarea className="ca-teambot-text" value={shared} spellCheck={false} onChange={(e) => setShared(e.target.value)} />
      </label>
      {fits.length > 0 && (
        <p className="ca-teambot-fits">
          <span>
            Only {fits.length === 1 ? 'fits' : 'fit'} you: {fits.slice(0, 6).map((w, i) => <span key={w}>{i > 0 && ', '}<mark>{w}</mark></span>)}{fits.length > 6 && ` and ${fits.length - 6} more`}.
          </span>{' '}
          <button type="button" className="ca-linkbtn" onClick={move}>Move {fits.length === 1 ? 'it' : 'them'} to your copy</button>
        </p>
      )}
      <label className="ca-teambot-field">
        <strong>For your copy only</strong>
        <textarea className="ca-teambot-text" value={own} spellCheck={false} placeholder="What you take out above but your copy still needs" onChange={(e) => setOwn(e.target.value)} />
      </label>
      {notes.length > 0 && (
        <div className="ca-teambot-field" role="group" aria-label="Start team memory with">
          <strong>Start team memory with</strong>
          <div className="ca-teambot-notes">
            {notes.map((n) => (
              <label key={n} className="ca-check">
                <CheckBox checked={picked.includes(n)} onChange={(on) => setPicked(on ? [...picked, n] : picked.filter((x) => x !== n))} />
                <span>{n}</span>
              </label>
            ))}
          </div>
        </div>
      )}
      <Failed why={error} />
      <div className="ca-teambot-go">
        <Button size="sm" variant="primary" disabled={busy || unsaved || !shared.trim()} onClick={() => void share()}>Share with {project}’s team</Button>
        {unsaved && <span>Save or cancel what you changed first.</span>}
      </div>
    </Part>
  );
}

/** What a person's line under Who has a copy says. */
export function copyWords(p: TeamBotCopy, team: TeamBot, now: number): string {
  if (p.since == null) return 'Hasn’t added it';
  const how = p.who.person === team.sharedBy.person ? `Shared it ${agoPhrase(team.sharedAt, now)}` : `Added it ${agoPhrase(p.since, now)}`;
  return `${how} · ${p.current ? 'Instructions up to date' : 'On earlier instructions'}`;
}

export function People({ team, now }: { team: TeamBot; now: number }) {
  return (
    <div role="list" aria-label="Who has a copy">
      {team.people.map((p) => (
        <div key={p.who.person} role="listitem" className="ca-teambot-row">
          <Face name={p.who.name} />
          <div>
            <strong>{p.who.mine ? 'You' : p.who.name}</strong>
            <span>{copyWords(p, team, now)}</span>
          </div>
        </div>
      ))}
    </div>
  );
}

function Copies({ team, now, onStop, children }: { team: TeamBot; now: number; onStop: () => void; children: ReactNode }) {
  return (
    <div className="ca-teambot">
      <Part title="Who has a copy" end={team.yours && <button type="button" className="ca-linkbtn" onClick={onStop}>Stop sharing…</button>}>
        <p>Each copy runs on its person’s computer and accounts. When someone types @{team.name}, their own copy answers.</p>
        <People team={team} now={now} />
        <p>Its schedules stay with whoever made them: yours run on your copy alone.</p>
      </Part>
      {children}
    </div>
  );
}

/** Asked before a bot is no longer shared, over its settings rather than in them: a dialog is a form,
 *  and one in the page's would send the page's. */
export function StopSharing({ bot, onBack }: { bot: BotItem; onBack: () => void }) {
  const { busy, error, run } = useDoing();
  const stop = () => void run(async () => {
    const own = await teamBotOp({ op: 'stop', bot: bot.id });
    onBack();
    replaceBotPage({ ...bot, ...own, shared: undefined, own: undefined }, 'team');
  });
  return (
    <Dialog
      title={`Stop sharing ${bot.name}?`}
      lede="Every copy goes on as its person’s own bot, with the instructions it has now and what the team’s memory holds. What you change after that reaches nobody else."
      busy={busy}
      onClose={onBack}
      onSubmit={stop}
      aside={<Failed why={error} />}
      foot={
        <>
          <Button size="sm" variant="ghost" disabled={busy} onClick={onBack}>Cancel</Button>
          <Button size="sm" variant="primary" type="submit" disabled={busy}>Stop sharing</Button>
        </>
      }
    />
  );
}

/** Its Team memory tab: what every copy knows, latest first, to add to and take from. */
export function BotMemory({ team, now, readOnly }: { team: TeamBot; now: number; readOnly?: boolean }) {
  const [text, setText] = useState('');
  const { busy, error, run } = useDoing();
  const add = async () => {
    if (busy || !text.trim()) return;
    if (await run(() => teamBotOp({ op: 'know', room: team.room, id: team.id, text }))) setText('');
  };
  return (
    <div className="ca-teambot">
      <p>What every copy knows. Any copy can add to it, and so can you. Each copy’s own notes and conversations stay private.</p>
      {!readOnly && (
        <div className="ca-teambot-add">
          <input
            aria-label="Something every copy should know"
            placeholder="Add something every copy should know"
            value={text}
            disabled={busy}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.nativeEvent.isComposing) return;
              e.preventDefault();
              void add();
            }}
          />
          <Button size="sm" disabled={busy || !text.trim()} onClick={() => void add()}>Add</Button>
        </div>
      )}
      <Failed why={error} />
      {team.memory.length === 0 && <p>Nothing yet.</p>}
      <div role="list" aria-label="Team memory">
        {team.memory.map((k) => (
          <div key={k.id} role="listitem" className="ca-teambot-row">
            <Face name={k.who.name} />
            <div>
              <p>{k.text}</p>
              <span>{[k.byHand ? (k.who.mine ? 'You' : k.who.name) : k.who.mine ? 'Your copy' : `${k.who.name}’s copy`, k.byHand ? 'Written by hand' : k.from, agoPhrase(k.at, now)].filter(Boolean).join(' · ')}</span>
            </div>
            {!readOnly && <Button variant="ghost" size="sm" icon="trash" aria-label="Remove for everyone" title="Remove for everyone" disabled={busy} onClick={() => void run(() => teamBotOp({ op: 'forget', room: team.room, id: team.id, entry: k.id }))} />}
          </div>
        ))}
      </div>
    </div>
  );
}

/** A change someone made to the shared instructions, for you to take or not. */
function Review({ bot, team }: { bot: BotItem; team: TeamBot }) {
  const { busy, error, run } = useDoing();
  const passed = standing(team, bot) === 'passed';
  const settle = (accept: boolean) => void run(async () => replaceBotPage({ ...bot, ...(await teamBotOp({ op: 'settle', bot: bot.id, version: team.version, accept })) }, 'settings'));
  const parts = changes(bot.prompt, team.prompt).filter((c) => c.kind !== 'same');
  const renamed = bot.name !== team.name || (bot.emoji ?? '') !== team.emoji;
  return (
    <div className={cx('ca-teambot-review', passed && 'is-passed')} role="group" aria-label="Changed instructions">
      <p><Icon name="pencil" size={14} /><span><strong>{team.changedBy.mine ? 'You' : team.changedBy.name} changed the shared instructions.</strong> {passed ? 'You kept the old ones.' : 'Your copy keeps the old ones until you accept.'}</span></p>
      <div className="ca-teambot-diff">
        {renamed && <p className="is-new">Now called {team.emoji} {team.name}</p>}
        {parts.map((c, i) => <p key={i} className={c.kind === 'old' ? 'is-old' : 'is-new'}><span className="ca-sr">{c.kind === 'old' ? 'Taken out: ' : 'Added: '}</span>{c.text}</p>)}
      </div>
      <Failed why={error} />
      <div className="ca-teambot-ends">
        {!passed && <Button size="sm" variant="ghost" disabled={busy} onClick={() => settle(false)}>Keep the old ones</Button>}
        <Button size="sm" variant="primary" disabled={busy} onClick={() => settle(true)}>Accept</Button>
      </div>
    </div>
  );
}

/** What everyone's copy starts from, at the head of a shared bot's settings: yours to change for
 *  everyone, once your copy goes by the latest. `adding` for one you have no copy of yet, whose
 *  instructions you read before you take one. */
export function SharedInstructions({ bot, draft, setDraft, team, locked }: { bot: BotItem | null; draft: Bot; setDraft: (b: Bot) => void; team?: TeamBot; locked?: boolean }) {
  const behind = !!bot && !!team && standing(team, bot) !== 'current';
  const fixed = !bot || behind || locked;
  return (
    <>
      {behind && !locked && <Review key={team.version} bot={bot} team={team} />}
      <Part title="Shared with the team">
        <p>{bot ? 'Everyone’s copy starts from these. Each person accepts a change before their copy uses it.' : 'What everyone’s copy starts from. Read them before you add yours: they’re what it goes by.'}</p>
        <textarea className="ca-teambot-text" aria-label="Shared instructions" value={draft.prompt} readOnly={fixed} spellCheck={false} onChange={(e) => setDraft({ ...draft, prompt: e.target.value })} />
      </Part>
    </>
  );
}
