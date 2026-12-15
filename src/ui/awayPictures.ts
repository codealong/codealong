// The pictures in the conversation of a session on another machine: one a reply shows
// (`![alt](/full/path.png)`, LocalImage.tsx) or a call sent you (SentFiles.tsx) is a file on
// that machine. The conversation says which session it is (`PicturesFrom`, SessionThread.tsx)
// and each item where it is in it (`ItemAt`, ThreadRows.tsx), and `useAwayPicture` asks that
// machine for the file by the path the item writes (api.ts `sessionPicture`), which keeps it
// here among the kept images once it came, so it shows as a picture pasted into a prompt does.
// A machine on a build from before, or away, says why it didn't come, and it can be asked again.

import { createContext, useContext, useEffect, useState } from 'react';
import { sessionPicture } from '../api';
import { errorText } from '../report';

/** The key of the session whose conversation this is, when it's on another machine. */
export const PicturesFrom = createContext<string | null>(null);

/** Where the item a picture is in sits in its session's conversation (`TranscriptItem`'s
 *  `cursor` and `n`), which the machine it's on reads the picture's path from. */
export const ItemAt = createContext<{ cursor: number; n: number } | null>(null);

/** A picture on another machine: not one to ask for here (`none`), asked for, kept here under
 *  `name` in the images folder, or why it didn't come. */
export type AwayPicture = { kind: 'none' } | { kind: 'coming' } | { kind: 'here'; name: string } | { kind: 'failed'; why: string };

/** The picture at `path` in the item it's in, from the machine its session is on, and a way to
 *  ask for it again after it didn't come. */
export function useAwayPicture(path: string): { picture: AwayPicture; again: () => void } {
  const key = useContext(PicturesFrom);
  const at = useContext(ItemAt);
  const cursor = at?.cursor ?? null;
  const n = at?.n ?? null;
  const [tries, setTries] = useState(0);
  const asked = key && cursor !== null && n !== null ? `${key}\n${cursor}\n${n}\n${path}\n${tries}` : null;
  const [got, setGot] = useState<{ asked: string; picture: AwayPicture } | null>(null);
  useEffect(() => {
    if (!asked || !key || cursor === null || n === null) return;
    let live = true;
    sessionPicture(key, cursor, n, path).then(
      (name) => live && setGot({ asked, picture: { kind: 'here', name } }),
      (err: unknown) => live && setGot({ asked, picture: { kind: 'failed', why: errorText(err) } }),
    );
    return () => {
      live = false;
    };
  }, [asked, key, cursor, n, path]);
  const again = () => setTries((t) => t + 1);
  if (!asked) return { picture: { kind: 'none' }, again };
  return { picture: got?.asked === asked ? got.picture : { kind: 'coming' }, again };
}
