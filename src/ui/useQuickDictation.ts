// Voice dictation controller for the quick panel (dictation.rs): tracks the active press,
// renders provisional words inline over the box's selection without mutating `text`, drops an
// active press when the panel hides or folds, and types settled words via execCommand so one
// Undo removes them.

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { hideQuick, onTalk, onTalked, showQuick, talkTo } from '../api';
import { saidAfter } from '../drafts';
import { useLatest } from '../latest';
import { place } from '../talk';
import type { Attachment, Talk } from '../types';

/** Where in the box a press that's being heard shows (dictation.rs `Talk::id`): the open of the
 *  panel it began in, and what was selected in the box then. */
export interface Heard {
  id: number;
  opens: number;
  start: number;
  end: number;
}

export interface QuickDictationArgs {
  input: RefObject<HTMLTextAreaElement | null>;
  text: string;
  textNow: RefObject<string>;
  attachedNow: RefObject<Attachment[]>;
  shown: boolean;
  shownNow: RefObject<boolean>;
  folded: boolean;
  inSendTo: boolean;
  inSendToNow: RefObject<boolean>;
  opens: number;
  opensNow: RefObject<number>;
  openedToHear: RefObject<boolean>;
  listen: boolean;
  start: () => void;
  listenToIt: () => void;
  setError: (message: string | null) => void;
  setInfo: (message: string | null) => void;
}

export interface QuickDictation {
  talk: Talk | null;
  talking: boolean;
  hearingHere: Heard | null;
  boxText: string;
}

export function useQuickDictation(args: QuickDictationArgs): QuickDictation {
  const { input, text, textNow, attachedNow, shown, shownNow, folded, inSendTo, inSendToNow, opens, opensNow, openedToHear, listen, start, listenToIt, setError, setInfo } = args;

  // What's being heard with the key held to talk, or the microphone beside the box, while the
  // panel is the window its words are for (dictation.rs): the words themselves show in the box
  // as they're heard (talk.ts), and the microphone says it's listening and how loud. Opened
  // only to hear it, from another app, the panel goes away again when nothing was said.
  const [talk, setTalk] = useState<Talk | null>(null);
  const talking = talk !== null && (talk.phase === 'listening' || talk.phase === 'settling');

  // The press whose words show in the box: which press, the open it began in, and what was
  // selected in the box as it began, which what's said is typed over. None while what's heard is
  // for another field of the panel's, or nothing is. Kept in a ref too, for what hears the
  // engine between two draws.
  const [heardAt, setHeardAt] = useState<Heard | null>(null);
  const heardRef = useRef<Heard | null>(null);
  const setHeard = (at: Heard | null) => {
    heardRef.current = at;
    setHeardAt(at);
  };

  // What the box shows while a press is heard into it: what it holds, with the words so far
  // where they'll be typed, in place of what was selected. Only shown: `text` is as it was, so
  // nothing is looked for, kept as a draft or lost on what's still changing, and what's said is
  // typed over the selection itself once it's settled (one Undo takes it out).
  const hearingHere = heardAt && talking && talk?.id === heardAt.id && heardAt.opens === opens && !inSendTo ? heardAt : null;
  const heardWords = hearingHere && talk ? saidAfter(text.slice(0, hearingHere.start), talk.text) : '';
  const boxText = hearingHere && heardWords ? text.slice(0, hearingHere.start) + heardWords + text.slice(hearingHere.end) : text;

  // The words heard are selected while they show, and what was selected before them is again
  // once they go (a field whose value is set loses its selection).
  const heardShown = useRef<Heard | null>(null);
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    if (hearingHere && heardWords) {
      el.setSelectionRange(hearingHere.start, hearingHere.start + heardWords.length);
      heardShown.current = hearingHere;
    } else if (heardShown.current) {
      el.setSelectionRange(heardShown.current.start, heardShown.current.end);
      heardShown.current = null;
    }
  }, [input, hearingHere, heardWords]);

  // The latest press the panel was told of (the engine tells it of the ones whose words are for
  // it), with the open it began in, noted at the first word of it: what a press may do here
  // goes by what the panel was then, not by what it has become since. `over` once it has ended
  // or the panel has dropped it. And the press the panel was opened to hear, once that has begun.
  const pressRef = useRef<{ id: number; opens: number; over: boolean } | null>(null);
  const heardFor = useRef<number | null>(null);
  const setErrorNow = useLatest(setError);
  const setInfoNow = useLatest(setInfo);

  // What's heard of a press whose words are for this panel, and what came of it. One that
  // failed says why here; one that heard nothing says so, or, when the panel was opened only to
  // hear it and holds nothing, puts the panel away again, so a key pressed by mistake leaves you
  // where you were.
  useEffect(
    () =>
      onTalk((t) => {
        if (t.to !== 'looking') return;
        const latest = pressRef.current;
        // An earlier press, settling after the next began: what it came to says and does
        // nothing over the one being heard. Its words still come (`talked`).
        if (latest && t.id < latest.id) return;
        setTalk(t);
        const going = t.phase === 'listening' || t.phase === 'settling';
        if (!latest || latest.id < t.id) {
          pressRef.current = { id: t.id, opens: opensNow.current, over: false };
          if (openedToHear.current) heardFor.current = t.id;
          openedToHear.current = false;
          // It shows in the box when the box has the keyboard and holds the prompt (not while it
          // finds a session to send to), over what's selected there. While an earlier press's
          // words still show in the box, that's where those are going, and the field's own
          // selection is of what's drawn, not of what it holds: this one goes on from there.
          const el = input.current;
          const before = heardRef.current;
          if (going && shownNow.current && el && document.activeElement === el && !inSendToNow.current) {
            const at = before && before.opens === opensNow.current ? before : { start: el.selectionStart, end: el.selectionEnd };
            setHeard({ id: t.id, opens: opensNow.current, start: at.start, end: at.end });
          }
        }
        if (going) return;
        // Over, with what was said typed (`talked`, before this) or nothing to type.
        const press = pressRef.current;
        if (press) press.over = true;
        if (heardRef.current?.id === t.id) setHeard(null);
        // Put away again only as the open that was for hearing it: opened for something else
        // since, the panel stays.
        const unasked = heardFor.current === t.id && press?.opens === opensNow.current && !textNow.current.trim() && attachedNow.current.length === 0;
        if (heardFor.current === t.id) heardFor.current = null;
        if (!shownNow.current) return;
        if (t.phase === 'failed') setErrorNow.current(t.message ?? 'Codealong couldn’t listen.');
        else if (t.phase === 'nothing' && unasked) void hideQuick();
        else if (t.phase === 'nothing' && t.message) setInfoNow.current(t.message);
      }),
    [input, textNow, attachedNow, shownNow, inSendToNow, opensNow, openedToHear, setErrorNow, setInfoNow],
  );

  // Put away while a press whose words are for it is going (Escape, a click elsewhere), or
  // folded to its chip, which is what a click elsewhere does to a panel that holds a prompt: the
  // press is dropped, its microphone off and what it heard put nowhere, rather than left
  // listening behind a panel that's gone, or bringing the panel back with it. Whichever field
  // of the panel's it was heard for, and wherever it has got to: the engine drops it by its id.
  useEffect(() => {
    if (shown && !folded) return;
    if (heardRef.current) setHeard(null);
    const press = pressRef.current;
    if (!press || press.over) return;
    press.over = true;
    // Not said when it fails: a press ends by itself as its key comes up, or after three minutes.
    void talkTo(false, press.id).catch(() => {});
  }, [shown, folded]);

  // Shift was down as the key came up (`Talked.start`): what was said starts as ⌘⏎ would, or set
  // to listen, as ⏎ would. Only for the press this box showed and took, in the open it began in:
  // asked a turn after it's typed, of the panel as it is by then.
  const startSpoken = useLatest((opened: number) => {
    if (opened !== opens || inSendTo || hearingHere) return;
    if (listen) listenToIt();
    else start();
  });

  // What was said (`talked`), put where its press was heard: typed over what was selected in the
  // box as the press began, as typing would be, so the box's own code hears it and one Undo takes
  // it out. An earlier press's words, said before the one the box is showing now, are typed
  // there too, and that one goes on after them. A press the box didn't show (another field of
  // the panel's had the keyboard, the panel has been opened for something else since) is put as
  // any window puts it (talk.ts `place`), where the keyboard is now, and starts nothing.
  useEffect(
    () =>
      onTalked((said) => {
        // The engine opens the panel on what was said when it isn't up; one that came anyway
        // goes the same way. Not said when it fails: there's nowhere left to say it.
        if (!shownNow.current) return void showQuick({ prompt: said.text }).catch(() => {});
        const press = pressRef.current;
        if (press && press.id === said.id) press.over = true;
        const at = heardRef.current;
        const el = input.current;
        const inBox = at && el && said.id !== undefined && said.id <= at.id && at.opens === opensNow.current && !inSendToNow.current ? at : null;
        if (!inBox || !el) {
          if (at && at.id === said.id) flushSync(() => setHeard(null));
          return place({ ...said, start: false });
        }
        // The box as it was before the press, for what was said to be typed into.
        flushSync(() => setHeard(null));
        el.focus();
        el.setSelectionRange(inBox.start, inBox.end);
        const typed = document.execCommand('insertText', false, saidAfter(el.value.slice(0, inBox.start), said.text));
        if (said.id !== inBox.id) {
          const caret = el.selectionStart;
          flushSync(() => setHeard({ ...inBox, start: caret, end: caret }));
        } else if (typed && said.start) window.setTimeout(() => startSpoken.current(inBox.opens), 0);
      }),
    [input, shownNow, inSendToNow, opensNow, startSpoken],
  );

  return { talk, talking, hearingHere, boxText };
}
