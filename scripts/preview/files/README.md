# Office views

Six eye-level views of the office and three finished ones, all from one model. The camera stays at 1.55 m, where a visitor’s eyes are.

![The drawing studio, looking north at 3 pm](renders/07-drawing-studio.jpg)

## What’s here

| Path | What it is | Size |
| --- | --- | --- |
| `renders/eye-level/` | Six more views, and the cameras they use | 9.3 MB |
| `kestrel-mark/` | The mark as a solid, for the web and for print | 14.2 MB |
| `drafts/rooms.json` | Each room’s size, light and finishes | 1.8 KB |

## Render them again

1. Change a room in `drafts/rooms.json`.
2. Run `npm run render -- --room plan-room`.
3. Compare the result with the last one in `/tmp/kestrel-preview/tour.html`.

> The sun is fixed at 3 pm on 21 June. Moving it changes every view, so render them all.
