// LaTeX math as Markdown.tsx draws it (native MathML via Temml), in replies and prompts alike,
// and as threadFind.ts reads it so a formula's text is found as it shows.
//
// Delimiter rules keep developer transcripts from turning currency ($5 to $10, $5-$10), shell
// variables ($HOME/$USER, ${foo}/${bar}) or escaped dollars (\$n\$) into math: single-dollar spans
// don't open before or close after whitespace, don't open after a word character or backslash, and
// don't close before a word character, `{` or `$`. Code spans win ahead of math in Markdown.tsx.
//
// Temml is loaded lazily the first time a window draws math (`useMath`), so windows with no math
// pay nothing for it, and rendered React MathML trees are cached in an LRU map (`KEEP_MATH`) so
// streaming replies and session switches reuse them without re-parsing. Output is converted from
// Temml's MathML AST directly into React elements (`toReact`), never `dangerouslySetInnerHTML`,
// with `trust: false` and a strict MathML tag allowlist.

import { createElement, Fragment, useEffect, useState, type CSSProperties, type ReactNode } from 'react';

/** Inline double-dollar math (`$$E = mc^2$$`), non-empty and trimmed at both ends so bare `$$`
 *  shell PIDs never pair across prose. One capture group: the expression. */
export const MATH_DISPLAY_INLINE = String.raw`(?<!\\)\$\$(?!\s)((?:[^$\\\n]|\\[^\n]){1,1000}?)(?<!\s)\$\$`;

/** Inline LaTeX `\(...\)`, stopping at another `\(` so an unclosed delimiter stays linear. One
 *  capture group: the expression. */
export const MATH_PAREN = String.raw`(?<!\\)\\\(((?:[^\\\n]|\\(?![()])[^\n]?){1,1000}?)\\\)`;

/** Inline single-dollar math (`$n$`, `$n - 1$`, `$0$`), Pandoc/GFM-style with `{` also blocked
 *  after the closing `$` so `${foo}/${bar}` stays plain text. One capture group: the expression. */
export const MATH_DOLLAR = String.raw`(?<![\\\w$])\$(?!\s)((?:[^$\\\n]|\\[^\n]){1,1000}?)(?<!\s)\$(?![\w{$])`;

/** A standalone display math block: `$$ … $$` (single- or multi-line) or `\[ … \]` (multi-line,
 *  or single-line when it looks like math rather than an escaped `[label]`). */
export interface MathBlock {
  text: string;
  closed: boolean;
  raw: string;
}

const OPEN_DOLLAR_BLOCK = /^\s*\$\$\s*$/;
const SINGLE_DOLLAR_BLOCK = /^\s*\$\$(.+)\$\$\s*$/;
const OPEN_BRACKET_BLOCK = /^\s*\\\[\s*$/;
const CLOSE_BRACKET_BLOCK = /^\s*\\\]\s*$/;
const SINGLE_BRACKET_BLOCK = /^\s*\\\[(.+)\\\]\s*$/;
/** A single-line `\[ … \]` is treated as display math only when its body has whitespace or a math
 *  operator/command, leaving escaped Markdown brackets like `\[P1\]` alone. */
const LOOKS_LIKE_MATH = /[\s\\=^_+\-*/{}<>]/;

/** Whether `line` opens a standalone display math block (used by Markdown.tsx `blocks` to end a
 *  preceding paragraph before a display equation). */
export function opensMathBlock(line: string): boolean {
  if (OPEN_DOLLAR_BLOCK.test(line) || OPEN_BRACKET_BLOCK.test(line)) return true;
  const singleDollar = SINGLE_DOLLAR_BLOCK.exec(line);
  if (singleDollar && singleDollar[1].trim() && !singleDollar[1].includes('$$')) return true;
  const singleBracket = SINGLE_BRACKET_BLOCK.exec(line);
  return !!(singleBracket && singleBracket[1].trim() && LOOKS_LIKE_MATH.test(singleBracket[1]));
}

/** Reads a standalone display math block starting at `lines[i]`, or null when none starts there. */
export function mathBlockAt(lines: string[], i: number): (MathBlock & { next: number }) | null {
  const line = lines[i];
  const singleDollar = SINGLE_DOLLAR_BLOCK.exec(line);
  if (singleDollar && singleDollar[1].trim() && !singleDollar[1].includes('$$')) {
    return { text: singleDollar[1].trim(), closed: true, raw: line, next: i + 1 };
  }
  const singleBracket = SINGLE_BRACKET_BLOCK.exec(line);
  if (singleBracket && singleBracket[1].trim() && LOOKS_LIKE_MATH.test(singleBracket[1])) {
    return { text: singleBracket[1].trim(), closed: true, raw: line, next: i + 1 };
  }
  const isDollar = OPEN_DOLLAR_BLOCK.test(line);
  if (!isDollar && !OPEN_BRACKET_BLOCK.test(line)) return null;
  const close = isDollar ? OPEN_DOLLAR_BLOCK : CLOSE_BRACKET_BLOCK;
  const body: string[] = [];
  let j = i + 1;
  while (j < lines.length && !close.test(lines[j])) body.push(lines[j++]);
  const closed = j < lines.length;
  const end = closed ? j + 1 : j;
  return {
    text: body.join('\n').trim(),
    closed,
    raw: lines.slice(i, end).join('\n'),
    next: end,
  };
}

/** Expressions longer than this stay plain text so a runaway block can't stall rendering. */
export const MATH_UP_TO = 2_000;

/** Cached rendered MathML trees (by display flag and expression), least recently used first. */
const KEEP_MATH = 400;

/** Standard MathML Core tags (plus `span`, which Temml uses for equation numbers) allowed when
 *  converting Temml's AST into React elements. */
const MATH_TAGS = new Set([
  'math',
  'mrow',
  'mi',
  'mn',
  'mo',
  'mtext',
  'mspace',
  'ms',
  'mfrac',
  'msqrt',
  'mroot',
  'mstyle',
  'merror',
  'mpadded',
  'mphantom',
  'msub',
  'msup',
  'msubsup',
  'munder',
  'mover',
  'munderover',
  'mmultiscripts',
  'mprescripts',
  'none',
  'mtable',
  'mtr',
  'mtd',
  'menclose',
  'semantics',
  'annotation',
  'span',
]);

/** Whether this environment's MathML elements implement `ElementCSSInlineStyle` (every modern
 *  browser does; jsdom does not, and React throws if given `style` on an element without `.style`). */
const mathSupportsStyle =
  typeof document === 'undefined' || 'style' in document.createElementNS('http://www.w3.org/1998/Math/MathML', 'math');

/** Temml AST node shape returned by `temml.__renderToMathMLTree`. */
interface TemmlNode {
  type?: string;
  text?: string;
  attributes?: Record<string, string>;
  classes?: string[];
  style?: Record<string, string>;
  children?: TemmlNode[];
}

const camel = (prop: string) => prop.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());

/** Converts a Temml MathML AST node into a React element tree, never raw HTML. */
function toReact(node: TemmlNode, key?: number): ReactNode {
  if (typeof node.text === 'string') return node.text;
  const kids = (node.children ?? []).map((child, i) => toReact(child, i));
  if (!node.type && !node.attributes) {
    return key === undefined ? createElement(Fragment, null, ...kids) : createElement(Fragment, { key }, ...kids);
  }
  const tag = node.type ?? 'span';
  if (!MATH_TAGS.has(tag)) {
    return key === undefined ? createElement(Fragment, null, ...kids) : createElement(Fragment, { key }, ...kids);
  }
  const props: Record<string, unknown> = key === undefined ? {} : { key };
  const style: Record<string, string> = {};
  if (node.style) {
    for (const [k, v] of Object.entries(node.style)) {
      if (v != null && v !== '') style[camel(k)] = v;
    }
  }
  if (node.attributes) {
    for (const [k, v] of Object.entries(node.attributes)) {
      // Never emit links or arbitrary DOM IDs from untrusted transcript math.
      if (k === 'href' || k === 'id') continue;
      if (k === 'style') {
        for (const decl of String(v).split(';')) {
          const at = decl.indexOf(':');
          if (at > 0) style[camel(decl.slice(0, at).trim())] = decl.slice(at + 1).trim();
        }
      } else if (k === 'class') {
        props.className = props.className ? `${props.className as string} ${v}` : v;
      } else {
        props[k] = v;
      }
    }
  }
  if (node.classes?.length) {
    const cls = node.classes.filter(Boolean).join(' ');
    if (cls) props.className = props.className ? `${props.className as string} ${cls}` : cls;
  }
  if ((tag === 'span' || mathSupportsStyle) && Object.keys(style).length > 0) {
    props.style = style as CSSProperties;
  }
  return createElement(tag, props, ...kids);
}

/** What renders LaTeX into native MathML React elements once Temml is loaded. */
export interface MathEngine {
  /** Renders `expr` into a cached `<math>` React tree, or null on error / oversize input. */
  render: (expr: string, display: boolean) => ReactNode | null;
}

function engineOf(temml: typeof import('temml').default): MathEngine {
  const cache = new Map<string, ReactNode | null>();
  return {
    render(expr: string, display: boolean): ReactNode | null {
      const trimmed = expr.trim();
      if (!trimmed || trimmed.length > MATH_UP_TO) return null;
      const key = `${display ? 'D' : 'I'}\n${trimmed}`;
      let hit = cache.get(key);
      if (hit === undefined) {
        try {
          const tree = temml.__renderToMathMLTree(trimmed, {
            displayMode: display,
            throwOnError: true,
            trust: false,
            maxExpand: 200,
          }) as TemmlNode;
          hit = toReact(tree);
        } catch {
          hit = null;
        }
      }
      cache.delete(key);
      cache.set(key, hit);
      if (cache.size > KEEP_MATH) cache.delete(cache.keys().next().value as string);
      return hit;
    },
  };
}

let loaded: MathEngine | null = null;
let loading: Promise<MathEngine> | null = null;

/** Loads Temml once and caches the engine. */
export function loadMath(): Promise<MathEngine> {
  loading ??= import('temml').then((m) => {
    loaded = engineOf(m.default);
    return loaded;
  });
  return loading;
}

/** What renders LaTeX in this window: null until Temml is loaded, which starts only when `wanted`
 *  (messages without math never fetch or parse Temml). */
export function useMath(wanted = true): MathEngine | null {
  const [engine, setEngine] = useState(loaded);
  useEffect(() => {
    if (engine || !wanted) return;
    let live = true;
    loadMath()
      .then((e) => live && setEngine(e))
      // Failing to load leaves math as its source text, which still reads.
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [engine, wanted]);
  return engine;
}
