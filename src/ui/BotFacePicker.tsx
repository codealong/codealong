// A bot's face in Bot settings (BotDialog.tsx): a tile at the start of its name's line, showing it
// as large as the dialog has room for, which opens a picker under it. The picker has the emoji
// picked for its name (emblems.rs `suggest_for_bot`: likeliest first, those your other bots wear
// last) side by side to take one of, and a field for one of your own; or, where an account draws
// (setup.ts `drawingAccount`), a picture of it that account draws (`Bot::drawn`, emblems.rs
// `Store::of_bot`): drawn now, as often as you like and from what you ask for if you say (calls.rs
// `draw_bot_face`), the pictures drawn side by side to pick one, which it wears once it's saved;
// or, not drawn here, once it's saved. A new bot gets the likeliest emoji as it's named.

import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { botEmoji, drawBotFace, getConfig } from '../api';
import { draws, HARNESS_WORD } from '../harness';
import { useLatest } from '../latest';
import { errorText } from '../report';
import { drawingAccountFor } from '../setup';
import type { AccountCfg, Bot, BotItem, DrawnFace, Emblem, Harness } from '../types';
import { PickerBox } from './LabelPicker';
import { Button, cx, Icon, Seg, SessionEmblem } from './primitives';

/** How long a name stands still before an emoji is picked for it. */
const NAME_SETTLES_MS = 700;

/** How many of the emoji picked for its name the picker shows: three rows of them. */
const IDEAS_SHOWN = 24;

/** Its face as it's being set: the emoji picked for its name, once the name has stood still a
 *  moment or the picker asks, while it's one picked for it (a new bot's, one with none; a new name
 *  picks again, and one you chose or it had stays, even when an answer comes after you chose);
 *  and who draws it, read from the settings. Held by the dialog, so it outlasts a look at Its
 *  work. A bot on another machine (`linked`) is never picked for here: its name and standing prompt
 *  would go to this machine's decision model, which its home machine's settings may not allow. */
export function useBotFace(draft: Bot, setDraft: Dispatch<SetStateAction<Bot>>, bot: BotItem | null, accounts: { harness: Harness | string }[], linked = false) {
  const [picked, setPicked] = useState(!bot?.emoji);
  // What was picked, and for what name.
  const [ideas, setIdeas] = useState<{ name: string; list: string[] } | null>(null);
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const latest = useLatest(draft);
  // Read as an answer comes, which can be after you chose one.
  const stillPicked = useLatest(picked);
  const askedFor = useRef('');
  const ask = (): Promise<string[]> => {
    if (linked) return Promise.resolve([]);
    setPicking(true);
    setError(null);
    const asked = latest.current.name.trim();
    askedFor.current = asked;
    return botEmoji(latest.current).then(
      (list) => {
        setPicking(false);
        setIdeas({ name: asked, list });
        // It wears the likeliest while its face is one picked for it, for the name it still has.
        if (list[0] && stillPicked.current && latest.current.name.trim() === asked) setDraft((d) => ({ ...d, emoji: list[0] }));
        return list;
      },
      (e: unknown) => {
        setPicking(false);
        setError(`Couldn't pick one: ${errorText(e)}`);
        return [];
      },
    );
  };
  const name = draft.name.trim();
  const drawn = useDrawn(latest);
  const saved: Emblem | null = bot?.face?.picture ? bot.face : null;
  useEffect(() => {
    if (linked || !picked || draft.drawn != null || !name || name === askedFor.current) return;
    // The picker may have asked for this name while it settled.
    const t = setTimeout(() => askedFor.current !== name && void ask(), NAME_SETTLES_MS);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- ask is recreated each render and reads latest.current; including it would reset the debounce timer on unrelated draft edits
  }, [name, picked, draft.drawn]);
  // Drawn by the account that draws for this bot's boundary, named by its harness once settings
  // are read; a face drawn already stays a choice with none.
  const [drawer, setDrawer] = useState<AccountCfg | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    // Unread, it says only Picture, offered while any account here draws.
    getConfig().then(
      (v) => live && setDrawer(drawingAccountFor(v.config, draft.account) ?? null),
      () => live && setDrawer(undefined),
    );
    return () => {
      live = false;
    };
  }, [draft.account]);
  return {
    picking,
    error,
    /** The emoji picked for its name, once asked: not for one named since. */
    ideas: ideas?.name === name ? ideas.list : null,
    ask,
    /** Its emoji is still one picked for it, not one you chose: what it wears until you do. */
    auto: picked,
    /** Emoji are picked for its name here: not for a bot on another machine. */
    suggests: !linked,
    /** One you chose or typed, which a new name doesn't change. */
    choose: (emoji: string) => {
      setPicked(false);
      setDraft((d) => ({ ...d, emoji }));
    },
    /** Has one picked for its name again, as before you chose. */
    letPick: () => setPicked(true),
    drawerWord: drawer ? (HARNESS_WORD[drawer.harness as Harness] ?? drawer.harness) : null,
    // One drawn already can go back to its emoji with none.
    canDraw: (drawer === undefined ? accounts.some((a) => draws(a.harness)) : !!drawer) || draft.drawn != null || bot?.drawn != null,
    ...drawn,
    /** Its picture, while it's drawn and has one: the one picked here, else the one it has. */
    picture: draft.drawn == null ? null : drawn.chosen ? { picture: drawn.chosen.picture, name: drawn.chosen.name } : saved,
    /** The picture it has, to go back to. */
    saved,
  };
}

/** The pictures drawn for it here (`draw_bot_face`), the latest first, and the one picked, which
 *  it wears once it's saved. One drawn is picked as it comes, unless you picked something else
 *  meanwhile (another picture, or Emoji): then it's only there to pick. */
function useDrawn(latest: { current: Bot }) {
  const [drawings, setDrawings] = useState<DrawnFace[]>([]);
  const [chosen, setChosen] = useState<DrawnFace | null>(null);
  const [drawing, setDrawing] = useState(false);
  const [drawError, setDrawError] = useState<string | null>(null);
  const picked = useLatest(chosen);
  return {
    drawings,
    chosen,
    drawing,
    drawError,
    /** Draws one now, from what you ask for, if anything. */
    draw: (ask: string) => {
      setDrawing(true);
      setDrawError(null);
      const was = picked.current;
      drawBotFace(latest.current, ask.trim() || null).then(
        (f) => {
          setDrawing(false);
          setDrawings((l) => [f, ...l]);
          if (latest.current.drawn != null && picked.current === was) setChosen(f);
        },
        (e: unknown) => {
          setDrawing(false);
          setDrawError(`Couldn't draw it: ${errorText(e)}`);
        },
      );
    },
    /** Picks one drawn here, or none to go back to the one it has. */
    pick: setChosen,
  };
}

export type BotFace = ReturnType<typeof useBotFace>;

/** Its face, first on the name's line: a tile that shows it and opens the picker. A bot on another
 *  machine (`linked`) is drawn there: its picture shows as it is, and one wearing an emoji can
 *  take another here. */
export function FaceButton({ draft, setDraft, bot, face, linked = false, fixed }: { draft: Bot; setDraft: Dispatch<SetStateAction<Bot>>; bot: BotItem | null; face: BotFace; linked?: boolean; /** Why it can't be changed here, where it can't. */ fixed?: string }) {
  const [open, setOpen] = useState(false);
  const why = fixed ?? (linked && draft.drawn != null ? 'Its picture, drawn on its home machine' : undefined);
  if (why) {
    return (
      <span className="ca-botdlg-faceanchor">
        <span className="ca-botdlg-face is-fixed" title={why}>
          <FaceShown draft={draft} picture={face.picture} picking={false} size={face.picture ? 40 : 30} />
        </span>
      </span>
    );
  }
  // Only that machine draws one.
  const offered = linked ? { ...face, canDraw: false } : face;
  return (
    <span className="ca-labelpick-anchor ca-botdlg-faceanchor">
      <button type="button" className={cx('ca-botdlg-face', open && 'is-open')} aria-label="Its face" aria-expanded={open} aria-haspopup="dialog" title="Its face: what its sessions wear" onClick={() => setOpen(!open)}>
        <FaceShown draft={draft} picture={face.picture} picking={face.picking} size={draft.drawn != null && face.picture ? 40 : 30} />
        <span className="ca-botdlg-face-edit" aria-hidden="true">
          <Icon name="pencil" size={10} />
        </span>
      </button>
      {open && <FacePicker draft={draft} setDraft={setDraft} bot={bot} face={offered} onClose={() => setOpen(false)} />}
    </span>
  );
}

/** Its face at `size`: its picture, else its emoji, else a robot while there's neither. */
function FaceShown({ draft, picture, picking, size }: { draft: Bot; picture: Emblem | null; picking: boolean; size: number }) {
  if (picture) return <SessionEmblem emblem={picture} of={draft.id} size={size} />;
  if (draft.emoji) return <SessionEmblem emblem={{ emoji: draft.emoji, name: draft.name }} of={draft.id} size={size} />;
  return <Icon name="robot" size={Math.round(size * 0.8)} className={cx('ca-botdlg-face-none', picking && 'is-picking')} />;
}

/** The picker under the tile: Emoji or Picture, where an account draws, and what each offers. */
function FacePicker({ draft, setDraft, bot, face, onClose }: { draft: Bot; setDraft: Dispatch<SetStateAction<Bot>>; bot: BotItem | null; face: BotFace; onClose: () => void }) {
  const drawn = draft.drawn != null;
  return (
    <PickerBox label="Its face" className="ca-facepick" onClose={onClose}>
      {face.canDraw && (
        <Seg
          className="ca-facepick-kind"
          label="What its face is"
          options={[
            { id: 'emoji', label: 'Emoji' },
            { id: 'picture', label: 'Picture', title: `${face.drawerWord ?? 'An account that draws'} draws it` },
          ]}
          value={drawn ? 'picture' : 'emoji'}
          onPick={(v) => setDraft((d) => ({ ...d, drawn: v === 'picture' ? (bot?.drawn ?? Date.now()) : null }))}
        />
      )}
      {drawn ? <PicturePane draft={draft} face={face} /> : <EmojiPane draft={draft} face={face} onClose={onClose} />}
    </PickerBox>
  );
}

/** The emoji picked for its name, side by side, and a field for one of your own. Asks for them as
 *  it opens, where nothing was asked for this name. */
function EmojiPane({ draft, face, onClose }: { draft: Bot; face: BotFace; onClose: () => void }) {
  const named = !!draft.name.trim();
  useEffect(() => {
    if (face.suggests && named && !face.ideas && !face.picking) void face.ask();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- run once as the picker opens so a failed or empty lookup doesn't re-ask automatically; Pick again asks after that
  }, []);
  const ideas = (face.ideas ?? []).slice(0, IDEAS_SHOWN);
  // One of your own leads, so what it wears is always there to see.
  const shown = draft.emoji && !ideas.includes(draft.emoji) ? [draft.emoji, ...ideas.slice(0, IDEAS_SHOWN - 1)] : ideas;
  const [own, setOwn] = useState('');
  // Unasked for this name, it's asking as it opens.
  const said = !face.suggests ? 'Emoji for its name are picked on its home machine: type or paste one here.' : face.error ?? (!named ? 'Name it, and emoji that suit its name show here.' : face.picking || !face.ideas ? 'Picking emoji for its name…' : !shown.length ? 'None picked for its name.' : null);
  return (
    <>
      {face.suggests && (
        <div className="ca-facepick-head">
          <span>For its name</span>
          <button type="button" className="ca-facepick-again" title="Pick again, for its name and standing prompt as they are" aria-label="Pick again" disabled={!named || face.picking} onClick={() => void face.ask()}>
            <Icon name="refresh" size={12} />
          </button>
        </div>
      )}
      {shown.length > 0 && (
        <div className="ca-facepick-grid" role="listbox" aria-label="Emoji for its name">
          {shown.map((e) => (
            <button
              key={e}
              type="button"
              role="option"
              aria-label={e}
              aria-selected={e === draft.emoji}
              className={cx('ca-facepick-emoji', e === draft.emoji && 'is-on')}
              onClick={() => {
                face.choose(e);
                onClose();
              }}
            >
              <SessionEmblem emblem={{ emoji: e, name: '' }} of={draft.id} size={24} />
            </button>
          ))}
        </div>
      )}
      {said && <p className="ca-facepick-note">{said}</p>}
      <input
        className="ca-labelpick-input ca-facepick-own"
        aria-label="An emoji of your own"
        value={own}
        maxLength={8}
        placeholder="Your own: type or paste one"
        onChange={(e) => {
          setOwn(e.target.value);
          if (e.target.value.trim()) face.choose(e.target.value.trim());
        }}
        onKeyDown={(e) => {
          if (e.key !== 'Enter') return;
          // Return takes it, and doesn't save the bot under the picker.
          e.preventDefault();
          onClose();
        }}
      />
    </>
  );
}

/** Its picture, large, and what draws it; Draw (Draw another, once there's one), from what you
 *  ask for if you say; the pictures drawn here side by side, with the one it has, to pick; and
 *  what it wears until it has one. */
function PicturePane({ draft, face }: { draft: Bot; face: BotFace }) {
  const [ask, setAsk] = useState('');
  // The ones drawn here, then the one it has, to go back to.
  const pictures: { face: DrawnFace | null; emblem: Emblem }[] = [...face.drawings.map((f) => ({ face: f, emblem: { picture: f.picture, name: f.name } })), ...(face.saved ? [{ face: null, emblem: face.saved }] : [])];
  const said = face.drawing ? 'Drawing it: a minute or so.' : face.drawError ? null : !face.picture ? "Draw it now, or it's drawn once you save." : null;
  const draw = () => draft.name.trim() && !face.drawing && face.draw(ask);
  return (
    <>
      <div className="ca-facepick-picture">
        <span className={cx('ca-facepick-big', face.drawing && 'is-drawing')}>{face.picture ? <SessionEmblem emblem={face.picture} of={draft.id} size={72} /> : <Icon name="photo" size={24} className="ca-botdlg-face-none" />}</span>
        <div className="ca-facepick-said">
          <p>{`${face.drawerWord ?? 'An account that draws'} draws a robot from its name and standing prompt, in the style Settings › Appearance gives drawn emblems, and from what you ask for below.`}</p>
          {said && <p>{said}</p>}
          {face.drawError && <p className="ca-form-error">{face.drawError}</p>}
        </div>
      </div>
      {/* Any drawn here shows to pick, the one it would wear among them or not. */}
      {face.drawings.length > 0 && (
        <div className="ca-facepick-grid ca-facepick-pics" role="listbox" aria-label="Pictures drawn for it">
          {pictures.map((p) => (
            <button
              key={p.emblem.picture}
              type="button"
              role="option"
              aria-label={p.face ? `Drawn: ${p.emblem.name}` : `Its own: ${p.emblem.name}`}
              aria-selected={face.chosen === p.face}
              className={cx('ca-facepick-emoji', face.chosen === p.face && 'is-on')}
              onClick={() => face.pick(p.face)}
            >
              <SessionEmblem emblem={p.emblem} of={draft.id} size={32} />
            </button>
          ))}
        </div>
      )}
      <div className="ca-facepick-drawrow">
        <input
          className="ca-labelpick-input ca-facepick-ask"
          aria-label="What to draw"
          value={ask}
          placeholder="What to draw, if you like"
          onChange={(e) => setAsk(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return;
            // Return draws, and doesn't save the bot under the picker.
            e.preventDefault();
            draw();
          }}
        />
        <Button variant="secondary" size="sm" disabled={face.drawing || !draft.name.trim()} title={draft.name.trim() ? 'Draw it now, from its name, its standing prompt and what you ask for' : 'Name it first'} onClick={draw}>
          {face.picture || face.drawings.length ? 'Draw another' : 'Draw'}
        </Button>
      </div>
      {draft.emoji && !face.picture && <p className="ca-facepick-note">{`Until then its sessions wear ${draft.emoji}.`}</p>}
    </>
  );
}
