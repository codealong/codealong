// Finding words in a PDF (PdfView.tsx), as ⌘F finds them in the file preview's other files. A
// page's text is laid out only near what's in view, so this reads every page's words from the
// document, one page at a time from the one in view on, once there's something to find, and has
// the pages that say it lay theirs out too, wherever they are: the find then marks, counts and
// scrolls to their matches as it does any text (WindowFind.tsx), this being its source for them.

import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { useLatest } from '../../latest';
import { pagesFound, pagesFrom, wordsOf, type PDFDocumentProxy } from '../../pdf';
import { spansIn } from '../../windowFind';
import { FindContext, useWindowFinder, type FindSource } from '../WindowFind';

/** How many of the pages found lay their text out at once: a long PDF that says it on every page
 *  would hold the window up with all of them together. */
const AT_ONCE = 8;
/** How many pages are read before the find hears of them. */
const READ_AT_ONCE = 10;

/** A page's words as they're laid out: its text nodes in order, with a break where a line of it
 *  ends (`<br>`), and where each node starts in the text. */
function laidOut(page: Element): { text: string; nodes: Text[]; starts: number[] } {
  const nodes: Text[] = [];
  const starts: number[] = [];
  let text = '';
  const walker = document.createTreeWalker(page, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node.nodeName === 'BR') text += '\n';
    if (node.nodeType !== Node.TEXT_NODE) continue;
    nodes.push(node as Text);
    starts.push(text.length);
    text += (node as Text).data;
  }
  return { text, nodes, starts };
}

export interface PdfFind {
  /** The pages to lay text out for, however far they are from what's in view. */
  pages: ReadonlySet<number>;
  /** A page has laid its text out (or, far from view again, put it away). */
  onText: (page: number, laid: boolean) => void;
}

/** Makes the PDF in `stage` a source of the file's find. */
export function usePdfFind(doc: PDFDocumentProxy, stage: RefObject<HTMLElement | null>, page: number): PdfFind {
  const finder = useWindowFinder();
  const pattern = useContext(FindContext);
  const pageNow = useLatest(page);
  // Each page's words, as far as they've been read, and the pages whose text is laid out.
  const [words, setWords] = useState<ReadonlyMap<number, string>>(new Map());
  const read = useRef(new Map<number, string>());
  const [laid, setLaid] = useState<ReadonlySet<number>>(new Set());
  const onText = useCallback((n: number, is: boolean) => {
    setLaid((was) => {
      if (was.has(n) === is) return was;
      const now = new Set(was);
      if (is) now.add(n);
      else now.delete(n);
      return now;
    });
  }, []);

  const finding = pattern !== null;
  useEffect(() => {
    if (!finding) return;
    let live = true;
    void (async () => {
      for (const n of pagesFrom(pageNow.current, doc.numPages)) {
        if (read.current.has(n)) continue;
        // One that can't be read has nothing to find.
        const text = await doc.getPage(n).then((p) => p.getTextContent()).then(wordsOf, () => '');
        if (!live) return;
        read.current.set(n, text);
        if (read.current.size % READ_AT_ONCE === 0) setWords(new Map(read.current));
      }
      setWords(new Map(read.current));
    })();
    return () => {
      live = false;
    };
  }, [doc, finding, pageNow]);

  const found = useMemo(() => (pattern ? pagesFound(pattern, words, pageNow.current, doc.numPages) : []), [pattern, words, doc, pageNow]);
  const waiting = useMemo(() => found.filter((n) => !laid.has(n)), [found, laid]);
  const pages = useMemo(() => {
    const later = new Set(waiting.slice(AT_ONCE));
    return new Set(found.filter((n) => !later.has(n)));
  }, [found, waiting]);

  const source = useMemo(() => {
    const s: FindSource = {
      el: () => stage.current?.querySelector<HTMLElement>('.ca-pdf-pages') ?? null,
      hits: (p, each) => {
        for (const page of stage.current?.querySelectorAll('.ca-pdf-text') ?? []) {
          const { text, nodes, starts } = laidOut(page);
          let n = 0;
          for (const s of spansIn(text, starts, p)) {
            const range = document.createRange();
            range.setStart(nodes[s.first], s.from);
            range.setEnd(nodes[s.last], s.to);
            if (!each({ range, key: page, n: n++ })) return;
          }
        }
      },
      earlier: 0,
      partial: false,
      reading: false,
      // Its pages are laid out as they're found: there's nothing further back to ask for.
      seek: () => finder?.noneBefore(s),
    };
    return s;
  }, [stage, finder]);
  useEffect(() => finder?.register(source), [finder, source]);
  // Told before the find reads the file for a new query (its effects run after this one's).
  const reading = finding && (words.size < doc.numPages || waiting.length > 0);
  useLayoutEffect(() => {
    if (source.reading === reading) return;
    source.partial = reading;
    source.reading = reading;
    if (reading) finder?.changed();
    // The last of them is laid out: counted at once, or the bar says it's done with the count of
    // before it, none at all where only it says it.
    else finder?.shown(source);
  }, [finder, source, reading]);

  return { pages, onText };
}
