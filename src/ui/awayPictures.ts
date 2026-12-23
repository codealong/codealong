// The pictures in the conversation of a session on another machine: one a reply shows
// (`![alt](/full/path.png)`, LocalImage.tsx) is a file on that machine. The conversation says which session it is (`PicturesFrom`, SessionThread.tsx)
// and each item where it is in it (`ItemAt`, ThreadRows.tsx), and `useAwayPicture` asks that
// machine for the file by the path the item writes (api.ts `sessionPicture`), which keeps it
// here among the kept images once it came, so it shows as a picture pasted into a prompt does,
// a couple at a time from each machine (`PICTURES_AT_ONCE`). A machine on a build from before,
// or away, says why it didn't come, and it can be asked again.

import { createContext, useContext, useEffect, useState } from 'react';
import { sessionPicture } from '../api';
import { errorText } from '../report';
import { teamKeyOf } from '../teammates';

/** The key of the session whose conversation this is, when it's on another machine: a teammate's
 *  only once their computer says it shares its files (SessionFiles.tsx). */
export const PicturesFrom = createContext<string | null>(null);

/** Where the item a picture is in sits in its session's conversation (`TranscriptItem`'s
 *  `cursor` and `n`), which the machine it's on reads the picture's path from. */
export const ItemAt = createContext<{ cursor: number; n: number } | null>(null);

/** A picture on another machine: not one to ask for here (`none`), asked for, kept here under
 *  `name` in the images folder, or why it didn't come. */
export type AwayPicture = { kind: 'none' } | { kind: 'coming' } | { kind: 'here'; name: string } | { kind: 'failed'; why: string };

/** How many pictures are asked of one machine at once. It sends them one at a time anyway
 *  (actions.rs `picture_from`), and each one asked holds one of the server's workers while it
 *  waits its turn, which a conversation of pictures would otherwise take all of. */
export const PICTURES_AT_ONCE = 2;

/** The pictures asked of each machine (by its key's `@<short>`, or the teammate's computer), and
 *  those waiting to be. */
const asking = new Map<string, { out: number; waiting: (() => void)[] }>();

/** `ask`, once fewer than `PICTURES_AT_ONCE` pictures are being asked of the machine `key` is on. */
export function inTurn<T>(key: string, ask: () => Promise<T>): Promise<T> {
  const machine = teamKeyOf(key)?.owner ?? (key.slice(0, key.indexOf(':') + 1) || key);
  const line = asking.get(machine) ?? { out: 0, waiting: [] };
  asking.set(machine, line);
  const go = () => {
    line.out++;
    return ask().finally(() => {
      line.out--;
      line.waiting.shift()?.();
    });
  };
  if (line.out < PICTURES_AT_ONCE) return go();
  return new Promise<T>((resolve, reject) => line.waiting.push(() => void go().then(resolve, reject)));
}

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
    inTurn(key, () => sessionPicture(key, cursor, n, path)).then(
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
