// What a bot's post or question is about (`about`, botConversation.ts `aboutLinks`), as chips on a
// line: a session, todo, schedule or bot by its link, a PR by its address. The engine hands a
// linked Mac's to the windows with each session's whole key already written for this one (peerfeed.rs
// `qualify_about`: `@mini:…` there, bare here), so those are found as this Mac's keys are, while a
// bot's name or a session's short id is still its Mac's (`ImagesFrom`), as in its words.

import { Fragment, useContext } from 'react';
import { codealongLinkOf, isSessionKey } from '../codealongLinks';
import { ImagesFrom } from './DescriptionEditor';
import { inline } from './Markdown';

function namesWholeKey(link: string): boolean {
  const to = codealongLinkOf(link);
  return to?.kind === 'session' && isSessionKey(to.name);
}

export function AboutLinks({ links }: { links: readonly string[] }) {
  const from = useContext(ImagesFrom);
  return (
    <div className="ca-md ca-botconv-about">
      <p>
        {links.map((link, i) => (
          <Fragment key={`${i}:${link}`}>
            {i > 0 && ' '}
            <ImagesFrom.Provider value={namesWholeKey(link) ? null : from}>{inline(link)}</ImagesFrom.Provider>
          </Fragment>
        ))}
      </p>
    </div>
  );
}
