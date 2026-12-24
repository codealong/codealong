// Something a bot said (a reply, a post, its ask to you), wherever a window shows it: whose Mac what
// it names is on, and where it was said, by which that Mac is asked for the pictures and files in it
// (LocalImage.tsx, filePreview/filesHere.tsx). A session's words are asked for by their place in its
// record (ThreadRows.tsx `Placed`); a bot's are in its own conversation, so they go by the bot and
// when it said them (`BOT_SAID`, the engine's actions/bots.rs `said_at`).

import type { ReactNode } from 'react';
import { botAddress, saidOn } from '../botConversation';
import { shortOf } from '../devices';
import { BOT_SAID, type BotItem } from '../types';
import { PicturesFrom } from './awayPictures';
import { ImagesFrom } from './DescriptionEditor';
import { Placed } from './ThreadRows';

/** What `bot` said at `at`, in its session `session`. What it said before it moved to the Mac it's
 *  on now is asked of neither: this one hasn't the files, and that one hasn't the bot. */
export function BotWords({ bot, session, at, children }: { bot: Pick<BotItem, 'id'>; session: string | null | undefined; at: number; children: ReactNode }) {
  const on = saidOn(bot, session);
  const asked = on !== null && on === shortOf(bot.id);
  return (
    <ImagesFrom.Provider value={on}>
      <PicturesFrom.Provider value={asked ? botAddress(bot.id) : null}>
        <Placed cursor={asked ? at : 0} n={asked ? BOT_SAID : 0}>
          {children}
        </Placed>
      </PicturesFrom.Provider>
    </ImagesFrom.Provider>
  );
}
