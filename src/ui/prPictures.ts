// The pictures in a PR's description that the window can't load: a file in a private repo
// (`https://github.com/<owner>/<name>/blob/<ref>/<path>?raw=true`, as an agent writes screenshots
// it committed), which GitHub gives only to a browser that's signed in. The description is
// GitHub's own HTML (PrInspector.tsx), so one that fails is heard by the page around it, asked of
// the engine, which reads it as `gh` is signed in (prpictures.rs), and shown in its place. A
// public repo's loads as it's written and is never asked for.

import type { SyntheticEvent } from 'react';
import { imageUrl, prPicture } from '../api';
import { errorText } from '../report';
import { inTurn } from './awayPictures';

/** A file in a repo on GitHub, which the engine can read; prpictures.rs `Named` has the rest. */
const IN_REPO = /^https:\/\/(github\.com\/[^/]+\/[^/]+\/(blob|raw)|raw\.githubusercontent\.com\/[^/]+\/[^/]+)\//;

/** For a description's `onErrorCapture`: a picture in it didn't load. Each is asked for once, a
 *  couple at a time; one that doesn't come stays as it was, and says why on hover. */
export function onPictureError(e: SyntheticEvent<HTMLElement>): void {
  const img = e.target;
  if (!(img instanceof HTMLImageElement) || img.dataset.asked) return;
  // In a `<picture>`, the one it picked for light or dark.
  const url = img.currentSrc || img.src;
  if (!IN_REPO.test(url)) return;
  img.dataset.asked = 'coming';
  void inTurn('github', () => prPicture(url))
    .then(
      (name) => {
        // Its sources would be picked over what came.
        img.closest('picture')?.querySelectorAll('source').forEach((s) => s.remove());
        img.removeAttribute('srcset');
        img.src = imageUrl(name);
      },
      (err: unknown) => {
        img.title = errorText(err);
      },
    )
    .finally(() => {
      img.dataset.asked = 'done';
    });
}
