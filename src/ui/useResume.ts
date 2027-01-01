// Where a session that isn't running goes on, on what and in which mode: what was picked for it in
// its box (SessionReply.tsx) and what that comes to, among what its account offers on the machine
// it's on. They're the chips a running one has: the place and the mode at the left of the foot
// (SessionAgent.tsx `BoxPlace`, ModeLabel.tsx), the model and effort beside Send. Nothing is asked
// of the session until a message is sent, which carries it (`how`).

import { useEffect, useState } from 'react';
import { shortOf } from '../devices';
import { farAccount, rememberResumed, resumeChoice, resumedAs, resumedIn, resumeIn, resumeMode, type ResumePicks } from '../start';
import type { Session, StartAccount, Way } from '../types';
import { offersResume, type ResumeSwitch } from './SessionAgent';

const NO_PICKS: ResumePicks = { agent: null, effort: null, place: null };

export function useResume(s: Session, way: Way | null, account: StartAccount | undefined) {
  const [picks, setPicks] = useState<ResumePicks>(NO_PICKS);
  useEffect(() => setPicks(NO_PICKS), [s.key]);
  if (way?.kind !== 'resume' || !account) return null;
  // One on another machine goes on there, as its accounts have it.
  const device = shortOf(s.key);
  const keptAs = resumedAs(account.name, device);
  const chosen = resumeChoice(device ? farAccount(account) : account, [], picks, resumedIn(keptAs), s.model);
  // Without a choice, a send resumes it in a terminal.
  if (!offersResume(chosen)) return null;
  const mode = resumeMode(chosen, s, picks.mode);
  const how = resumeIn(chosen, mode?.asked);
  const place = chosen.places.find((p) => p.place === chosen.placeNow);
  return {
    agent: { picks, chosen, onPicks: setPicks } satisfies ResumeSwitch,
    mode,
    pickMode: (id: string) => setPicks((p) => ({ ...p, mode: id })),
    /** What a send asks for. */
    how,
    /** Where it goes on, as its box says it. */
    where: place && { place: place.place, label: place.label, behind: !!place.behind },
    /** The next of its account's goes on where this one went. */
    went: () => how && rememberResumed(keptAs, how.place),
  };
}
