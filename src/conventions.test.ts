// CLAUDE.md's conventions that a search can check, checked: each rule here is a pattern, where
// it's at home, and the places that break it today, counted. A rule that's only written down
// drifts while many agents work at once, each reading a few screens of a file; the ones a test
// held (the commands, the styles' classes, `cfg(target_os)` in os/) had no breaks when the code
// was audited on 2026-11-19, and the ones below had the counts listed.
//
// The lists only go down. A file with more of a pattern than its line allows, or a new file
// with any, fails, and the failure says what to do instead. A file with fewer fails too, asking
// for its number to be lowered, so the room made isn't used by the next change. Raising a number
// is for a use the rule doesn't fit, with the reason in the commit: a reviewer sees the diff.
//
// How the code is read. The windows, by the tree vite's own parser makes of each file: a
// comment, a string and a label aren't code there, so none hides a use or is taken for one. The
// engine, as text, once a lexer that knows Rust's comments and strings (`rustRead`) has blanked
// the comments and strings and cut the test modules; the first tests hold it to the real files.
// Read here rather than by a cargo test, as commands.test.ts reads the engine: this takes
// seconds and needs no build, and a landing that changes code it reads runs it (land.sh).
//
// Each rule says exactly what it counts, which is the plain form of a break and no more: a
// chord kept in a constant of the window's own and a status set by a function called for it
// get past, and a reviewer is what's left. Where the plain form is wider than the rule (a
// harness named at all, where the rule is about deciding by one), the list holds today's and
// the commit that raises a number says why. These are here to stop the easy drift, not to
// prove a rule holds.
import { parseSync } from 'vite';
import { describe, expect, it } from 'vitest';

const windows = import.meta.glob<string>(['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./testing/**', '!./wire/**'], { query: '?raw', import: 'default', eager: true });
const rust = import.meta.glob<string>(['../src-tauri/src/**/*.rs', '../src-tauri/peer/src/**/*.rs', '../src-tauri/peer/types/src/**/*.rs', '../src-tauri/vt/src/**/*.rs', '../src-tauri/crates/*/src/**/*.rs'], { query: '?raw', import: 'default', eager: true });
const buildScripts = import.meta.glob<string>(['../src-tauri/build.rs', '../src-tauri/peer/build.rs', '../src-tauri/vt/build.rs', '../src-tauri/crates/*/build.rs'], { query: '?raw', import: 'default', eager: true });
const manifests = import.meta.glob<string>(['../src-tauri/Cargo.toml', '../src-tauri/peer/Cargo.toml', '../src-tauri/peer/types/Cargo.toml', '../src-tauri/vt/Cargo.toml', '../src-tauri/crates/*/Cargo.toml'], { query: '?raw', import: 'default', eager: true });

/** A file's name as the lists write it: from the repo's root. */
const named = (path: string) => (path.startsWith('../') ? path.slice(3) : `src/${path.slice(2)}`);

// ── The windows, as their parser reads them ─────────────────────────────────────────────────

type Node = { type: string } & Record<string, unknown>;
const isNode = (n: unknown): n is Node => !!n && typeof n === 'object' && typeof (n as Node).type === 'string';
const called = (n: unknown, name: string | Set<string>) => isNode(n) && n.type === 'Identifier' && (typeof name === 'string' ? n.name === name : name.has(n.name as string));
const KEYS = new Set(['metaKey', 'ctrlKey']);
const WHOSE = new Set(['Mine', 'Yours', 'Others']);

/** What an element is called on the page: `button`, `Icon`. */
const tagOf = (n: Node): unknown => ((n.openingElement as Node).name as Node).name;
/** An icon, or one of two, or one that's there at times. */
const anIcon = (n: unknown): boolean => {
  if (!isNode(n)) return false;
  if (n.type === 'JSXElement') return /Icon$/.test(String(tagOf(n)));
  if (n.type === 'JSXExpressionContainer' || n.type === 'ParenthesizedExpression') return anIcon(n.expression);
  if (n.type === 'ConditionalExpression') return anIcon(n.consequent) && anIcon(n.alternate);
  return n.type === 'LogicalExpression' && n.operator === '&&' && anIcon(n.right);
};

/** Where a node keeps types, which say nothing of what runs. */
const TYPES = new Set(['typeAnnotation', 'typeArguments', 'typeParameters', 'returnType', 'superTypeArguments', 'implements']);

/** Sonar-style cognitive complexity of a TS/TSX AST subtree: control-flow breaks add
 *  `1 + nesting` (`else if` and `else` add `1`), nested functions add nesting depth, and each
 *  run of `&&`/`||`/`??` in expression order adds `1` when the operator changes. Flat `switch` cases add nothing. */
function tsBodyCognitive(body: unknown): number {
  let score = 0;
  const walkLogical = (n: unknown, nest: number, state: { op: string | null }) => {
    if (!isNode(n)) return;
    if (n.type === 'ParenthesizedExpression') return walkLogical(n.expression, nest, state);
    if (n.type === 'LogicalExpression') {
      walkLogical(n.left, nest, state);
      const op = String(n.operator ?? '');
      if (op !== state.op) {
        score += 1;
        state.op = op;
      }
      walkLogical(n.right, nest, state);
      return;
    }
    walk(n, nest);
  };
  const walk = (n: unknown, nest: number, isElseIf = false) => {
    if (Array.isArray(n)) return n.forEach((each) => walk(each, nest));
    if (!isNode(n) || n.type === 'TSTypeAliasDeclaration' || n.type === 'TSInterfaceDeclaration') return;
    switch (n.type) {
      case 'IfStatement':
        score += isElseIf ? 1 : 1 + nest;
        walk(n.test, nest);
        walk(n.consequent, nest + 1);
        if (n.alternate) {
          if (isNode(n.alternate) && n.alternate.type === 'IfStatement') {
            walk(n.alternate, nest, true);
          } else {
            score += 1;
            walk(n.alternate, nest + 1);
          }
        }
        return;
      case 'SwitchStatement':
        score += 1 + nest;
        walk(n.discriminant, nest);
        walk(n.cases, nest + 1);
        return;
      case 'ForStatement':
      case 'ForInStatement':
      case 'ForOfStatement':
      case 'WhileStatement':
      case 'DoWhileStatement':
        score += 1 + nest;
        for (const k in n) if (k !== 'type' && k !== 'body' && !TYPES.has(k)) walk(n[k], nest);
        walk(n.body, nest + 1);
        return;
      case 'CatchClause':
        score += 1 + nest;
        walk(n.body, nest + 1);
        return;
      case 'ConditionalExpression':
        score += 1 + nest;
        walk(n.test, nest);
        walk(n.consequent, nest + 1);
        walk(n.alternate, nest + 1);
        return;
      case 'LogicalExpression':
        walkLogical(n, nest, { op: null });
        return;
      case 'ArrowFunctionExpression':
      case 'FunctionExpression':
      case 'FunctionDeclaration':
        walk(n.body, nest + 1);
        return;
      default:
        for (const k in n) if (k !== 'type' && !TYPES.has(k)) walk(n[k], nest);
    }
  };
  walk(body, 0);
  return score;
}

const COMPONENT_WRAPPERS = new Set(['forwardRef', 'memo']);

/** Unwraps `forwardRef(…)`, `memo(…)`, `React.forwardRef(…)`, `React.memo(…)` and TS casts
 *  around a function or arrow expression so wrapped components stay covered by the ratchet. */
function unwrapFunctionExpr(node: unknown): Node | null {
  let cur = node;
  while (isNode(cur)) {
    if (cur.type === 'ArrowFunctionExpression' || cur.type === 'FunctionExpression') return cur;
    if (
      cur.type === 'ParenthesizedExpression' ||
      cur.type === 'TSAsExpression' ||
      cur.type === 'TSSatisfiesExpression' ||
      cur.type === 'TSTypeAssertion'
    ) {
      cur = cur.expression;
      continue;
    }
    if (cur.type === 'CallExpression' && Array.isArray(cur.arguments) && cur.arguments.length > 0) {
      const callee = cur.callee;
      const isWrapper =
        called(callee, COMPONENT_WRAPPERS) ||
        (isNode(callee) && callee.type === 'MemberExpression' && !callee.computed && called(callee.property, COMPONENT_WRAPPERS));
      if (isWrapper) {
        cur = cur.arguments[0];
        continue;
      }
    }
    return null;
  }
  return null;
}

/** Named top-level functions, components (including `forwardRef`/`memo`), hooks, and class methods
 *  in a parsed TS/TSX program, mapped to their cognitive complexity (max if a name repeats). */
function tsCognitiveIn(program: Node): Record<string, number> {
  const out: Record<string, number> = {};
  const record = (name: string, body: unknown) => {
    const c = tsBodyCognitive(body);
    if (c > (out[name] ?? -1)) out[name] = c;
  };
  const visitTop = (stmt: unknown) => {
    if (!isNode(stmt)) return;
    if (stmt.type === 'ExportNamedDeclaration' || stmt.type === 'ExportDefaultDeclaration') {
      visitTop(stmt.declaration);
      return;
    }
    if (stmt.type === 'FunctionDeclaration' && isNode(stmt.id) && typeof stmt.id.name === 'string') {
      record(stmt.id.name, stmt.body);
    } else if (stmt.type === 'VariableDeclaration' && Array.isArray(stmt.declarations)) {
      for (const decl of stmt.declarations) {
        if (!isNode(decl) || !isNode(decl.id) || typeof decl.id.name !== 'string' || !isNode(decl.init)) continue;
        const fn = unwrapFunctionExpr(decl.init);
        if (fn) record(decl.id.name, fn.body);
      }
    } else if (stmt.type === 'ClassDeclaration' && isNode(stmt.id) && typeof stmt.id.name === 'string' && isNode(stmt.body) && Array.isArray(stmt.body.body)) {
      for (const member of stmt.body.body) {
        if (!isNode(member) || member.type !== 'MethodDefinition' || !isNode(member.key) || typeof member.key.name !== 'string' || !isNode(member.value)) continue;
        record(`${stmt.id.name}.${member.key.name}`, member.value.body);
      }
    } else {
      const fn = unwrapFunctionExpr(stmt);
      if (fn && isNode(fn.id) && typeof fn.id.name === 'string') record(fn.id.name, fn.body);
    }
  };
  if (Array.isArray(program.body)) program.body.forEach(visitTop);
  return out;
}

/** What the windows' rules count in one file, in what runs (not in its types):
 *  - `keys`: `metaKey` or `ctrlKey` read off something (`e.metaKey`, `e['ctrlKey']`) or taken
 *    out of it (`const { metaKey } = e`); not one set, on a made-up event (`{ metaKey: true }`,
 *    `init.metaKey = true`);
 *  - `chords`: a call of `chordPressed` whose chord, or some of it, is written into it;
 *  - `storage`: `localStorage` itself, read, handed on or taken out of `window`; not a
 *    property someone named so;
 *  - `whose`: a word for whose something is, alone, as a choice or a heading says it (`Mine`),
 *    quoted or on the page;
 *  - `iconButtons`: a `<button>` with an icon in it and nothing else, whichever icon it is now;
 *  - `complexity`: cognitive complexity of each top-level function, component, hook, or method. */
function uses(file: string, source: string): { keys: number; chords: number; storage: number; whose: number; iconButtons: number; complexity: Record<string, number> } {
  const { program, errors } = parseSync(file, source, { lang: file.endsWith('.tsx') ? 'tsx' : 'ts' });
  if (errors.length) throw new Error(`${file} doesn't parse: ${errors[0].message}`);
  const found = { keys: 0, chords: 0, storage: 0, whose: 0, iconButtons: 0, complexity: tsCognitiveIn(program as unknown as Node) };
  const walk = (n: unknown, parent?: Node, grand?: Node) => {
    if (Array.isArray(n)) return n.forEach((each) => walk(each, parent, grand));
    if (!isNode(n) || n.type === 'TSTypeAliasDeclaration' || n.type === 'TSInterfaceDeclaration') return;
    // `const { name } = …`, and `x.name = …`.
    const taken = n.type === 'Property' && parent?.type === 'ObjectPattern' && !n.computed;
    const set = parent?.type === 'AssignmentExpression' && parent.operator === '=' && parent.left === n;
    if (n.type === 'MemberExpression' && !set && (n.computed ? isNode(n.property) && KEYS.has(n.property.value as string) : called(n.property, KEYS))) found.keys++;
    if (taken && called(n.key, KEYS)) found.keys++;
    if (n.type === 'CallExpression' && (called(n.callee, 'chordPressed') || (isNode(n.callee) && called(n.callee.property, 'chordPressed')))) {
      const chord = (n.arguments as unknown[])[0];
      const written = isNode(chord) && (chord.type === 'Literal' ? typeof chord.value === 'string' : chord.type === 'TemplateLiteral' && (chord.quasis as { value: { raw: string } }[]).some((q) => q.value.raw.trim()));
      if (written) found.chords++;
    }
    if ((n.type === 'Literal' || n.type === 'JSXText') && typeof n.value === 'string' && WHOSE.has(n.value.trim())) found.whose++;
    if (n.type === 'JSXElement' && tagOf(n) === 'button') {
      const inside = (n.children as Node[]).filter((c) => !(c.type === 'JSXText' && !String(c.value).trim()) && !(c.type === 'JSXExpressionContainer' && (c.expression as Node).type === 'JSXEmptyExpression'));
      if (inside.length > 0 && inside.every(anIcon)) found.iconButtons++;
    }
    if (taken && called(n.key, 'localStorage')) found.storage++;
    // The name as a key (`{ localStorage: 1 }`), or said twice by a `{ localStorage }` taken
    // out, which is counted above, isn't a use of its own.
    const key = !!parent && !parent.computed && (parent.key === n || (!!parent.shorthand && grand?.type === 'ObjectPattern'));
    if (called(n, 'localStorage') && !key) found.storage++;
    for (const k in n) if (k !== 'type' && !TYPES.has(k)) walk(n[k], n, parent);
  };
  walk(program);
  return found;
}

let read: Record<string, ReturnType<typeof uses>> | undefined;
/** Every window file's counts, parsed once. */
const inWindows = () => (read ??= Object.fromEntries(Object.entries(windows).map(([path, text]) => [named(path), uses(path, text)])));

// ── The engine, as Rust's lexer reads it ────────────────────────────────────────────────────

/** A Rust file with its comments blanked to spaces, and what its quotes hold too unless
 *  `strings`: a character for a character and line ends as they were, so a place in what this
 *  returns is the same place in the file. It knows what a text search doesn't: a `//` or a
 *  brace in a string, a raw string (`r#"…"#`) over many lines, a block comment inside another,
 *  and a quote that starts a lifetime (`'a`) rather than a character (`'a'`, `'\''`). */
function rustRead(text: string, strings: boolean): string {
  const out: string[] = [];
  let kept = 0;
  for (let i = 0; i < text.length; ) {
    const [c, next] = [text[i], text[i + 1]];
    // One past what starts here when it's a comment or quoted, and how long its quotes are.
    let [end, open, close] = [-1, 0, 0];
    if (c === '/' && next === '/') {
      end = text.indexOf('\n', i);
      if (end < 0) end = text.length;
    } else if (c === '/' && next === '*') {
      end = i + 2;
      for (let depth = 1; end < text.length && depth; ) {
        if (text.startsWith('/*', end)) [depth, end] = [depth + 1, end + 2];
        else if (text.startsWith('*/', end)) [depth, end] = [depth - 1, end + 2];
        else end++;
      }
    } else if (c === '"') {
      end = i + 1;
      while (end < text.length && text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
      [end, open, close] = [Math.min(end + 1, text.length), 1, 1];
    } else if ((c === 'r' || (c === 'b' && next === 'r')) && !/\w/.test(text[i - 1] ?? '')) {
      const raw = /^b?r(#*)"/.exec(text.slice(i, i + 80));
      if (raw) {
        const closing = `"${raw[1]}`;
        const at = text.indexOf(closing, i + raw[0].length);
        [end, open, close] = at < 0 ? [text.length, raw[0].length, 0] : [at + closing.length, raw[0].length, closing.length];
      }
    } else if (c === "'") {
      if (next === '\\') end = text.indexOf("'", i + 3) + 1 || text.length;
      else if (text[i + 2] === "'") end = i + 3;
      else if (text[i + 3] === "'" && next >= '\uD800' && next <= '\uDBFF') end = i + 4;
      if (end > 0) [open, close] = [1, 1];
    }
    if (end < 0) {
      i++;
      continue;
    }
    if (c === '/' || !strings) {
      out.push(text.slice(kept, i + open), text.slice(i + open, end - close).replace(/[^\n]/g, ' '));
      kept = end - close;
    }
    i = end;
  }
  out.push(text.slice(kept));
  return out.join('');
}

/** `#[cfg(…)]` for what only tests build: `test`, or an `all(…)` with `test` among its own
 *  conditions, wherever among them (not an `any(…)`, nor a `not(test)`). */
const CFG_TEST = String.raw`#\[cfg\(\s*(?:test|all\((?:[^()]|\([^()]*\))*?\btest\b(?:[^()]|\([^()]*\))*\))\s*\)\]`;
/** A module declared: any attributes, `mod name`. Read from `rustRead`'s text with strings
 *  blanked, where a comment among them is only space and a test that quotes one isn't one. */
const MOD = String.raw`\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*`;
/** A module only tests build, with its body, and one that's a file of its own. */
const TEST_MODULE = new RegExp(`${CFG_TEST}${MOD}\\{`, 'g');
const TEST_FILE = new RegExp(`${CFG_TEST}${MOD};`, 'g');
const ANY_FILE = new RegExp(`${MOD};`, 'g');

/** A Rust file without its test modules, wherever in it they are and however deep (peer's
 *  api.rs has types after its tests): each from its `#[cfg(test)]` to the brace that closes
 *  it, which is counted in the code alone, so a brace in a string in the tests isn't one.
 *  Something else under `#[cfg(test)]` (a function for the tests, outside their module) stays,
 *  and is read as the file's own. */
function untested(rust: string): string {
  const text = rust.replace(/\r\n/g, '\n');
  const code = rustRead(text, false);
  const out: string[] = [];
  let at = 0;
  for (const opens of code.matchAll(TEST_MODULE)) {
    if (opens.index < at) continue;
    let end = opens.index + opens[0].length;
    for (let depth = 1; end < code.length && depth; end++) depth += code[end] === '{' ? 1 : code[end] === '}' ? -1 : 0;
    // Its lines go whole: the indent before it and the line end after it.
    let from = opens.index;
    while (from > at && (text[from - 1] === ' ' || text[from - 1] === '\t')) from--;
    out.push(text.slice(at, from));
    at = text[end] === '\n' ? end + 1 : end;
  }
  out.push(text.slice(at));
  return out.join('');
}

/** The files only tests build with: a module another file declares under `#[cfg(test)]`
 *  (`mod fixtures;` in board.rs is board/fixtures.rs; one with a `#[path]` is where that
 *  says), and the modules such a file declares in its turn. */
function testOnly(files: Record<string, string>): Set<string> {
  const tidy = (p: string) => {
    let was = '';
    while (was !== p) [was, p] = [p, p.replace(/\/[^/.]+\/\.\.\//, '/')];
    return p;
  };
  /** The files of the modules `pattern` finds declared in the file at `path`. */
  const declared = (path: string, pattern: RegExp) => {
    const text = files[path].replace(/\r\n/g, '\n');
    const beside = path.replace(/\/[^/]+$/, '');
    // A file's modules are beside lib.rs, main.rs and mod.rs, and in a folder of its name otherwise.
    const dir = /\/(?:lib|main|mod)\.rs$/.test(path) ? beside : path.replace(/\.rs$/, '');
    return [...rustRead(text, false).matchAll(pattern)].flatMap((mod) => {
      // Its `#[path]` is a string: read from the same place in the file as written.
      const where = /#\[path\s*=\s*"([^"]+)"\]/.exec(text.slice(mod.index, mod.index + mod[0].length))?.[1];
      return where ? [tidy(`${beside}/${where}`)] : [`${dir}/${mod[1]}.rs`, `${dir}/${mod[1]}/mod.rs`];
    });
  };
  const out = new Set<string>();
  const next = Object.keys(files).flatMap((path) => declared(path, TEST_FILE));
  for (let path = next.pop(); path; path = next.pop()) {
    if (!(path in files) || out.has(path)) continue;
    out.add(path);
    next.push(...declared(path, ANY_FILE));
  }
  return out;
}

const tests = testOnly(rust);
const engine = Object.fromEntries(Object.entries(rust).filter(([path]) => !tests.has(path)));
/** An engine file as its rules read it: only its code, with no test modules, comments and what
 *  quotes hold blanked, and each run of space one space, so how it's laid out changes nothing. */
const code = (text: string) => rustRead(untested(text), false).replace(/\s+/g, ' ');

/** What's between the braces of the item `named` finds in a Rust file's code. */
function bodyOf(rustFile: string, item: RegExp): string {
  const text = code(rustFile);
  const at = text.search(item);
  const open = at < 0 ? -1 : text.indexOf('{', at);
  if (open < 0) return '';
  let [depth, end] = [1, open + 1];
  for (; end < text.length && depth; end++) depth += text[end] === '{' ? 1 : text[end] === '}' ? -1 : 0;
  return text.slice(open + 1, end - 1);
}

/** How many fields a struct has: each name before a `:` that isn't a path's `::`. */
const fieldsOf = (rustFile: string, struct: string) => bodyOf(rustFile, new RegExp(`\\bstruct ${struct}\\b`)).match(/\b[a-z_]\w* ?:(?!:)/g)?.length ?? 0;

/** The engine's module a file is part of: `src-tauri/crates/engine/src/board` for board.rs and board/prs.rs. */
const moduleOf = (file: string) => file.replace(/^(src-tauri\/(?:peer\/(?:types\/)?|crates\/[^/]+\/)?src\/[^/]+?)(?:\.rs|\/.*)$/, '$1');

/** A harness named: one of the enum's variants, not something of the enum's own
 *  (`Harness::from_config`). */
const NAMED = /\bHarness::[A-Z][a-z]\w*/g;

/** A status set: an assignment to a `status` whose value names a `Status` before its statement
 *  ends, however it's worked out (`s.status = if … { Status::Unread } else { … }`). */
const STATUS = /\.status\s*=(?!=)[^;]{0,240}?\bStatus::/g;

/** The first argument of each curl the engine runs, as it's written where curl is run: the
 *  array beside `http::curl()`, or the first `.arg(…)` or `.args([…])` of the command made of
 *  it, whatever else that command is given first. Null when it isn't a string written there. */
function curlFirst(rustFile: string): (string | null)[] {
  const plain = untested(rustFile);
  const [kept, blanked] = [rustRead(plain, true), rustRead(plain, false)];
  return [...blanked.matchAll(/http::curl\(\)/g)].map((run) => {
    const from = run.index + run[0].length;
    // To the end of its statement, which a `;` in a header's string isn't.
    const end = blanked.indexOf(';', from);
    const rest = kept.slice(from, end < 0 ? undefined : end);
    const list = /^\s*,\s*&?\[\s*|\.args?\(\s*&?\[?\s*/.exec(rest);
    // A string, or a raw one: what it holds.
    const first = list && /^(?:"((?:[^"\\]|\\.)*)"|r(#*)"([\s\S]*?)"\2)/.exec(rest.slice(list.index + list[0].length));
    return first ? (first[1] ?? first[3]) : null;
  });
}

/** Every top-level module name referenced through `crate::` in a Rust file's non-test code,
 *  whether written directly (`crate::codex::foo`, `crate::r#board`) or inside a grouped import
 *  (`use crate::{codex, harness::Adapter}`). Nested brace groups under a named module
 *  (`crate::{foo::{board, codex}}`) only yield the top-level module (`foo`), while anonymous
 *  nested groups (`crate::{{codex, harness}}`) recurse into their entries. */
function crateModules(rustFile: string): string[] {
  const src = code(rustFile);
  const out: string[] = [];
  const identAt = (pos: number): [string, number] | null => {
    const m = /^(?:r#)?([A-Za-z_]\w*)/.exec(src.slice(pos));
    return m ? [m[1], pos + m[0].length] : null;
  };
  const readGroup = (open: number): number => {
    let i = open + 1;
    while (i < src.length) {
      while (i < src.length && (src[i] === ' ' || src[i] === ',')) i++;
      if (i >= src.length || src[i] === '}') return i + 1;
      if (src[i] === '{') {
        i = readGroup(i);
      } else {
        const id = identAt(i);
        if (id) {
          if (id[0] !== 'self') out.push(id[0]);
          i = id[1];
        }
      }
      // Skip the rest of this group entry (e.g. `::{board, codex}`, ` as b`), ignoring nested braces.
      for (let depth = 0; i < src.length; i++) {
        if (src[i] === '{') depth++;
        else if (src[i] === '}') {
          if (depth === 0) return i + 1;
          depth--;
        } else if (src[i] === ',' && depth === 0) {
          i++;
          break;
        }
      }
    }
    return i;
  };
  const root = /\bcrate\s*::\s*/g;
  for (let hit = root.exec(src); hit; hit = root.exec(src)) {
    const at = hit.index + hit[0].length;
    if (src[at] === '{') {
      root.lastIndex = readGroup(at);
    } else {
      const id = identAt(at);
      if (id && id[0] !== 'self') out.push(id[0]);
    }
  }
  return out;
}

/** Each reference through `crate::` in `src` (as `rustRead` leaves it), as its module and the
 *  name after the module: `crate::send::Sender::You` is `send` and `Sender`, `use
 *  crate::harness::{Answer, Switch}` is `harness` twice, and `use crate::{send::sent, glance}` is
 *  `send` with `sent` and `glance` with none, as is any module named alone. */
function crateItems(src: string): [string, string | null][] {
  const out: [string, string | null][] = [];
  /** A group's entries at its own level: `{a, b::{c, d}}` is `a` and `b::{c, d}`. */
  const entries = (group: string): string[] => {
    const list: string[] = [];
    let [depth, from] = [0, 1];
    for (let i = 0; i < group.length; i++) {
      if (group[i] === '{') depth++;
      else if (group[i] === '}') depth--;
      if ((group[i] === ',' && depth === 1) || (group[i] === '}' && depth === 0)) {
        list.push(group.slice(from, i).trim());
        from = i + 1;
      }
    }
    return list.filter(Boolean);
  };
  const name = (text: string) => {
    const id = /^(?:r#)?(\w+)/.exec(text.trim())?.[1];
    return id === undefined || id === 'self' ? null : id;
  };
  /** What a path names, from its module on. */
  const path = (text: string): [string, string | null][] => {
    if (text.startsWith('{')) return entries(text).flatMap(path);
    const m = /^(?:r#)?(\w+)\s*(?:as\s+\w+|::\s*([\s\S]*))?$/.exec(text);
    if (!m || m[1] === 'self') return [];
    const rest = m[2]?.trim() ?? '';
    return rest.startsWith('{') ? entries(rest).map((entry): [string, string | null] => [m[1], name(entry)]) : [[m[1], rest ? name(rest) : null]];
  };
  /** Where the group whose `{` is at `open` ends, past its `}`. */
  const close = (open: number) => {
    for (let i = open, depth = 0; i < src.length; i++) {
      if (src[i] === '{') depth++;
      else if (src[i] === '}' && --depth === 0) return i + 1;
    }
    return src.length;
  };
  const root = /\bcrate\s*::\s*/g;
  for (let hit = root.exec(src); hit; hit = root.exec(src)) {
    const at = hit.index + hit[0].length;
    // A path reaches as far as its names and `::`s go, and a group after the last.
    const reach = /^(?:(?:r#)?\w+\s*::\s*)*(?:(?:r#)?\w+|\{)/.exec(src.slice(at, at + 400))?.[0] ?? '';
    const end = reach.endsWith('{') ? close(at + reach.length - 1) : at + reach.length;
    out.push(...path(src.slice(at, end)));
    root.lastIndex = Math.max(end, at);
  }
  return out;
}

const RUST_CLOSURE_PREV_KW = new Set(['move', 'async', 'static', 'return', 'break', 'yield', 'else', 'if', 'while', 'match', 'in']);
const CFG_TEST_ATTR = new RegExp(`^${CFG_TEST}$`);
const CLOSE_DELIM: Record<string, string> = { '{': '}', '(': ')', '[': ']' };

/** True when `||` at `idx` in comment/string-blanked Rust `body` starts a zero-arg closure
 *  (`|| expr`, `move || expr`, `f(|| expr)`) rather than a binary boolean OR (`a || b`, `r#move || b`). */
function isRustClosureOr(body: string, idx: number): boolean {
  let p = idx - 1;
  while (p >= 0 && /\s/.test(body[p])) p--;
  if (p < 0) return true;
  const ch = body[p];
  if (ch === ')' || ch === ']' || ch === '}' || ch === '?' || ch === '"' || ch === "'") return false;
  if (ch === '#') {
    let q = p;
    while (q > 0 && body[q] === '#') q--;
    if (body[q] === '"') return false;
  }
  if (/[A-Za-z0-9_]/.test(ch)) {
    let start = p;
    while (start > 0 && /[A-Za-z0-9_]/.test(body[start - 1])) start--;
    if (start >= 2 && body[start - 1] === '#' && body[start - 2] === 'r' && (start === 2 || !/[A-Za-z0-9_]/.test(body[start - 3]))) {
      return false;
    }
    return RUST_CLOSURE_PREV_KW.has(body.slice(start, p + 1));
  }
  return true;
}

type RustHeader = { bodyNext: boolean; paren: number; bracket: number; pat: 'none' | 'let' | 'for'; outer: RustHeader | null };

const RUST_CONTROL_SPEC: Record<string, { bodyNext: boolean; pat: 'none' | 'for'; flat: boolean }> = {
  else: { bodyNext: true, pat: 'none', flat: true },
  loop: { bodyNext: true, pat: 'none', flat: false },
  for: { bodyNext: false, pat: 'for', flat: false },
  if: { bodyNext: false, pat: 'none', flat: false },
  match: { bodyNext: false, pat: 'none', flat: false },
  while: { bodyNext: false, pat: 'none', flat: false },
};

/** Sonar-style cognitive complexity of a Rust function body (already comment/string blanked). */
function rustBodyCognitive(body: string): number {
  const tokRe = /\b(?:else\s+if|if|else|match|for|while|loop|let|in)\b|=>|==|!=|<=|>=|&&|\|\||[{}()[\];=]/g;
  let score = 0;
  const stack: { nest: boolean; savedHeader: RustHeader | null }[] = [];
  let nest = 0;
  let header: RustHeader | null = null;
  let lastBool: string | null = null;
  const atHeaderTop = () => header !== null && header.paren === 0 && header.bracket === 0;
  for (const m of body.matchAll(tokRe)) {
    const t = m[0];
    if (/^[a-z]/.test(t) && m.index >= 2 && body[m.index - 1] === '#' && body[m.index - 2] === 'r') continue;
    if (t === '&&' || t === '||') {
      if (t === '||' && isRustClosureOr(body, m.index)) {
        lastBool = null;
      } else if (t !== lastBool) {
        score += 1;
        lastBool = t;
      }
      continue;
    }
    if (t === '(' || t === ')' || t === '[' || t === ']') {
      if (header) {
        if (t === '(') header.paren += 1;
        else if (t === ')') header.paren = Math.max(0, header.paren - 1);
        else if (t === '[') header.bracket += 1;
        else header.bracket = Math.max(0, header.bracket - 1);
      }
      continue;
    }
    if (t === '==' || t === '!=' || t === '<=' || t === '>=') continue;
    lastBool = null;
    if (t === '=' || t === 'in' || t === 'let' || t === '=>' || t === ';') {
      if (!atHeaderTop() || !header) continue;
      if (t === '=' && header.pat === 'let') header.pat = 'none';
      else if (t === 'in' && header.pat === 'for') header.pat = 'none';
      else if (t === 'let' && !header.bodyNext) header.pat = 'let';
      else if (t === '=>' && !header.bodyNext) header = header.outer;
      else if (t === ';') header = header.outer;
      continue;
    }
    if (t === '{') {
      const isControlBody = header !== null && (header.bodyNext || (atHeaderTop() && header.pat === 'none'));
      stack.push(isControlBody ? { nest: true, savedHeader: header!.outer } : { nest: false, savedHeader: header });
      if (isControlBody) nest += 1;
      header = null;
      continue;
    }
    if (t === '}') {
      const top = stack.pop();
      if (top?.nest) nest -= 1;
      header = top?.savedHeader ?? null;
      continue;
    }
    const spec = t.startsWith('else') && t.includes('if') ? { bodyNext: false, pat: 'none' as const, flat: true } : RUST_CONTROL_SPEC[t];
    if (spec) {
      score += spec.flat ? 1 : 1 + nest;
      header = { bodyNext: spec.bodyNext, paren: 0, bracket: 0, pat: spec.pat, outer: header };
    }
  }
  return score;
}

/** Skips a balanced `{…}`, `(…)`, or `[…]` group starting at `openIdx` and returns the index right after its closer. */
function skipBalanced(src: string, openIdx: number, end = src.length): number {
  const open = src[openIdx];
  const close = CLOSE_DELIM[open];
  if (!close) return openIdx + 1;
  let depth = 0;
  for (let i = openIdx; i < end; i++) {
    if (src[i] === open) depth++;
    else if (src[i] === close && --depth === 0) return i + 1;
  }
  return end;
}

/** Skips a `<…>` generic list at `openIdx`, jumping over nested `{…}`/`(…)`/`[…]` (such as const
 *  generic expressions `{ 1 << 2 }`) and ignoring `->` and `=>`. */
function skipAngle(src: string, openIdx: number, end = src.length): number {
  let depth = 0;
  for (let i = openIdx; i < end; ) {
    const c = src[i];
    if (c in CLOSE_DELIM) {
      i = skipBalanced(src, i, end);
      continue;
    }
    if (c === '<') depth++;
    else if (c === '>' && src[i - 1] !== '-' && src[i - 1] !== '=' && --depth === 0) return i + 1;
    i++;
  }
  return end;
}

/** Walks `src[from..end]` at delimiter depth 0, skipping balanced `{…}`, `(…)`, `[…]`, and
 *  optionally `<…>`, stopping at the first index where `stop(i)` returns true. */
function walkRustTopLevel(src: string, from: number, end: number, skipAngles: boolean, stop: (i: number) => boolean): number {
  for (let i = from; i < end; ) {
    if (stop(i)) return i;
    const c = src[i];
    if (c in CLOSE_DELIM) i = skipBalanced(src, i, end);
    else if (skipAngles && c === '<') i = skipAngle(src, i, end);
    else i++;
  }
  return end;
}

function skipRustWs(src: string, i: number, end: number): number {
  while (i < end && /\s/.test(src[i])) i++;
  return i;
}

function readRustWord(src: string, i: number, end: number): [string, number] | null {
  const at = src.startsWith('r#', i) ? i + 2 : i;
  const m = /^[A-Za-z_]\w*/.exec(src.slice(at, end));
  return m ? [m[0], at + m[0].length] : null;
}

function scanRustBodyOrSemi(src: string, from: number, end: number): [number, '{' | ';' | null] {
  const at = walkRustTopLevel(src, from, end, true, (i) => src[i] === '{' || src[i] === ';');
  return [at, at < end ? (src[at] as '{' | ';') : null];
}

/** Formats an `impl` header (between `impl` and `{`) into `Type` or `<Type as Trait>`. */
function formatRustImpl(rawHeader: string): string {
  let s = rawHeader.trim();
  if (s.startsWith('<')) s = s.slice(skipAngle(s, 0)).trim();
  let forAt = -1;
  let whereAt = -1;
  walkRustTopLevel(s, 0, s.length, true, (i) => {
    if (i > 0 && /[A-Za-z0-9_#]/.test(s[i - 1])) return false;
    if (s.startsWith('where', i) && !/[A-Za-z0-9_]/.test(s[i + 5] ?? '')) {
      whereAt = i;
      return true;
    }
    if (forAt < 0 && s.startsWith('for', i) && !/[A-Za-z0-9_]/.test(s[i + 3] ?? '')) forAt = i;
    return false;
  });
  if (whereAt >= 0) s = s.slice(0, whereAt).trim();
  const tidy = (t: string) =>
    t
      .replace(/\s+/g, ' ')
      .replace(/\s*::\s*/g, '::')
      .replace(/\s*,\s*/g, ', ')
      .replace(/\(\s+/g, '(')
      .replace(/\s+\)/g, ')')
      .replace(/<\s+/g, (m, offset, str) => (str[offset - 1] === '<' ? m : '<'))
      .replace(/\s+>/g, (m, offset, str) => (str[offset + m.length] === '>' ? m : '>'))
      .trim();
  return forAt >= 0 ? `<${tidy(s.slice(forAt + 3))} as ${tidy(s.slice(0, forAt))}>` : tidy(s);
}

const RUST_QUALIFIERS = new Set(['async', 'unsafe', 'default']);
const RUST_SEMI_ITEMS = new Set(['use', 'type', 'static']);
const RUST_TYPE_ITEMS = new Set(['struct', 'enum', 'union']);

/** Consumes an `extern ["ABI"]` prefix; returns the next index and whether it was a `{…}` foreign block. */
function advanceExtern(src: string, next: number, end: number): [number, boolean] {
  let j = next;
  if (src[j] === '"') {
    const closeQ = src.indexOf('"', j + 1);
    j = closeQ < 0 ? end : skipRustWs(src, closeQ + 1, end);
  }
  return src[j] === '{' ? [skipBalanced(src, j, end), true] : [j, false];
}

/** Scans a Rust item scope (`file`, `mod`, `impl`, `trait`, or brace macro like `calls!`),
 *  recording each non-test function's cognitive complexity in `out`. */
function scanRustScope(src: string, start: number, end: number, prefix: string, out: Record<string, number>) {
  let i = start;
  let cfgTest = false;
  const qualify = (name: string) => (prefix ? `${prefix}::${name}` : name);
  const skipToSemi = (from: number) => {
    const at = walkRustTopLevel(src, from, end, false, (p) => src[p] === ';');
    return at < end ? at + 1 : end;
  };
  while ((i = skipRustWs(src, i, end)) < end) {
    if (src[i] === '#' && src[i + 1] === '!' && src[i + 2] === '[') {
      i = skipBalanced(src, i + 2, end);
      continue;
    }
    if (src[i] === '#' && src[i + 1] === '[') {
      const attrEnd = skipBalanced(src, i + 1, end);
      if (CFG_TEST_ATTR.test(src.slice(i, attrEnd))) cfgTest = true;
      i = attrEnd;
      continue;
    }
    if (src[i] in CLOSE_DELIM) {
      cfgTest = false;
      i = skipBalanced(src, i, end);
      continue;
    }
    const w = readRustWord(src, i, end);
    if (!w) {
      if (src[i] === ';') cfgTest = false;
      i++;
      continue;
    }
    const [word, afterWord] = w;
    const next = skipRustWs(src, afterWord, end);
    if (word === 'pub') {
      i = src[next] === '(' ? skipBalanced(src, next, end) : next;
      continue;
    }
    if (RUST_QUALIFIERS.has(word)) {
      i = next;
      continue;
    }
    if (word === 'extern') {
      const [after, wasBlock] = advanceExtern(src, next, end);
      if (wasBlock) cfgTest = false;
      i = after;
      continue;
    }
    if (word === 'const') {
      const peek = readRustWord(src, next, end);
      if (peek && (peek[0] === 'fn' || peek[0] === 'unsafe' || peek[0] === 'extern')) {
        i = next;
      } else {
        cfgTest = false;
        i = skipToSemi(next);
      }
      continue;
    }
    const gated = cfgTest;
    cfgTest = false;
    if (word === 'fn' || word === 'trait' || word === 'mod') {
      const itemName = readRustWord(src, next, end);
      if (!itemName) {
        i = next;
        continue;
      }
      const [delimAt, delim] = scanRustBodyOrSemi(src, itemName[1], end);
      if (delim !== '{') {
        i = delim === ';' ? delimAt + 1 : delimAt;
        continue;
      }
      const bodyEnd = skipBalanced(src, delimAt, end);
      if (!gated) {
        const key = qualify(itemName[0]);
        if (word === 'fn') {
          const c = rustBodyCognitive(src.slice(delimAt, bodyEnd));
          if (c > (out[key] ?? -1)) out[key] = c;
        } else {
          scanRustScope(src, delimAt + 1, bodyEnd - 1, key, out);
        }
      }
      i = bodyEnd;
      continue;
    }
    if (word === 'impl') {
      const [delimAt, delim] = scanRustBodyOrSemi(src, next, end);
      if (delim !== '{') {
        i = delim === ';' ? delimAt + 1 : delimAt;
        continue;
      }
      const bodyEnd = skipBalanced(src, delimAt, end);
      if (!gated) scanRustScope(src, delimAt + 1, bodyEnd - 1, qualify(formatRustImpl(src.slice(next, delimAt))), out);
      i = bodyEnd;
      continue;
    }
    if (RUST_SEMI_ITEMS.has(word)) {
      i = skipToSemi(next);
      continue;
    }
    if (RUST_TYPE_ITEMS.has(word)) {
      const [delimAt, delim] = scanRustBodyOrSemi(src, next, end);
      i = delim === '{' ? skipBalanced(src, delimAt, end) : delim === ';' ? delimAt + 1 : delimAt;
      continue;
    }
    if (src[next] === '!') {
      let j = skipRustWs(src, next + 1, end);
      if (word === 'macro_rules') {
        const mName = readRustWord(src, j, end);
        if (mName) j = skipRustWs(src, mName[1], end);
      }
      if (src[j] in CLOSE_DELIM) {
        const bodyEnd = skipBalanced(src, j, end);
        // Recurse into brace-delimited item macros like `calls! { … }`, but never into `macro_rules!`.
        if (src[j] === '{' && word !== 'macro_rules' && !gated) scanRustScope(src, j + 1, bodyEnd - 1, prefix, out);
        i = bodyEnd;
      } else {
        i = j;
      }
      continue;
    }
    i = afterWord;
  }
}

/** Cognitive complexity of every non-test top-level or impl/trait function in a Rust file,
 *  qualified by its enclosing `mod`/`impl`/`trait` (`Type::method`, `<Type as Trait>::method`).
 *  Standalone `#[cfg(test)]` functions and `impl` blocks are excluded; nested `fn` helpers stay
 *  inside their enclosing function's body score instead of double-counting. */
function rustCognitive(rustFile: string): Record<string, number> {
  const src = rustRead(untested(rustFile), false);
  const out: Record<string, number> = {};
  scanRustScope(src, 0, src.length, '', out);
  return out;
}

// ── What's there against what a list allows ─────────────────────────────────────────────────

/** How many each file has, for the files that have any and that aren't the rule's home. */
function counted(files: string[], home: (file: string) => boolean, count: (file: string) => number): Record<string, number> {
  const out: Record<string, number> = {};
  for (const file of files) {
    const hits = home(file) ? 0 : count(file);
    if (hits) out[file] = hits;
  }
  return out;
}
const engineFiles = Object.fromEntries(Object.entries(engine).map(([path, text]) => [named(path), text]));
const inEngine = (count: RegExp | ((text: string) => number), home: (file: string) => boolean) => {
  const measure = typeof count === 'function' ? count : (text: string) => code(text).match(count)?.length ?? 0;
  return counted(Object.keys(engineFiles), home, (file) => measure(engineFiles[file]));
};

/** What's wrong between what's there and what the list allows, a line for each file. */
function drift(found: Record<string, number>, allowed: Record<string, number>, instead: string): string[] {
  const said: string[] = [];
  for (const file of [...new Set([...Object.keys(found), ...Object.keys(allowed)])].sort()) {
    const [has, may] = [found[file] ?? 0, allowed[file] ?? 0];
    if (has > may) said.push(`${file} has ${has}, and the list allows ${may}. ${instead}`);
    else if (has < may) said.push(`${file} has ${has} now, fewer than the ${may} the list allows: lower its number in src/conventions.test.ts${has ? '' : ' (take its line out)'}.`);
  }
  return said;
}

/** The names the engine's lib.rs re-exports from a crate below it (`pub use codealong_…`): a
 *  module of theirs, which the engine names as its own. */
function belowTheEngine(): Set<string> {
  const below = new Set<string>();
  for (const [, rest] of code(engineFiles['src-tauri/crates/engine/src/lib.rs']).matchAll(/\bpub use codealong_\w+([^;]*);/g)) {
    for (const entry of /\{([^}]*)\}/.exec(rest)?.[1].split(',') ?? [rest]) {
      const name = /\bas\s+(\w+)\s*$/.exec(entry)?.[1] ?? /(\w+)\s*$/.exec(entry)?.[1];
      if (name) below.add(name);
    }
  }
  return below;
}

/** The names an engine module's own file re-exports from a crate below the engine (`pub use
 *  codealong_…`, or `pub(crate) use`), which a reference through the module names where they are. */
function fromBelow(module: string): Set<string> {
  const names = new Set<string>();
  const text = engineFiles[`src-tauri/crates/engine/src/${module}.rs`] ?? engineFiles[`src-tauri/crates/engine/src/${module}/mod.rs`] ?? '';
  for (const [statement] of code(text).matchAll(/\bpub(?:\([^)]*\))? use codealong_\w+[^;]*;/g)) {
    for (const piece of statement.slice(0, -1).split(/[{},]/)) {
      const id = /\bas\s+(\w+)\s*$/.exec(piece)?.[1] ?? /(?:^|::|\s)(\w+)\s*$/.exec(piece)?.[1];
      if (id && !/::\s*$/.test(piece)) names.add(id);
    }
  }
  return names;
}

/** Whether the engine has a module of this name of its own: a name lib.rs re-exports from a crate
 *  below it isn't. */
const engineModule = (m: string) => [`${m}.rs`, `${m}/mod.rs`].some((f) => `src-tauri/crates/engine/src/${f}` in engineFiles);

/** What each of the engine's modules names of its others, outside tests, with how many times: by a
 *  path through `crate::`, or through `super::` where that's the engine's root. A name a module only
 *  re-exports from a crate below is named where it is. */
const engineNames = (() => {
  let kept: Map<string, Map<string, number>> | undefined;
  return () => {
    if (kept) return kept;
    const below = belowTheEngine();
    const reexported = new Map<string, Set<string>>();
    const names = new Map<string, Map<string, number>>();
    for (const [file, text] of Object.entries(engineFiles)) {
      const path = /^src-tauri\/crates\/engine\/src\/(.+)\.rs$/.exec(file)?.[1].replace(/\/mod$/, '').split('/');
      if (!path || path[0] === 'lib' || path[0] === 'bin') continue;
      const [module] = path;
      if (!names.has(module)) names.set(module, new Map());
      const to = names.get(module)!;
      // `super` once for each folder down is the root: `super::send` in idle.rs, `super::super::send` in claude/send.rs.
      const root = new RegExp(`(?<!super\\s*::\\s*)\\b(?:super\\s*::\\s*){${path.length}}(?!super\\b)`, 'g');
      for (const [m, item] of crateItems(rustRead(untested(text), false).replace(root, 'crate::'))) {
        if (m === module || below.has(m) || !engineModule(m)) continue;
        if (!reexported.has(m)) reexported.set(m, fromBelow(m));
        if (item && reexported.get(m)!.has(item)) continue;
        to.set(m, (to.get(m) ?? 0) + 1);
      }
    }
    return (kept = names);
  };
})();

/** The references that the engine's modules `from` picks make to its modules but those `but`
 *  picks, by their pair (`chrome -> devtools`). */
function namesAbove(from: (module: string) => boolean, but: (module: string) => boolean): Record<string, number> {
  const found: Record<string, number> = {};
  for (const [module, names] of engineNames()) {
    if (from(module)) for (const [m, n] of names) if (!but(m)) found[`${module} -> ${m}`] = n;
  }
  return found;
}

/** The loops among `modules`, each as the names of those that reach each other round, in order. */
function loopsAmong(modules: Set<string>, names: Map<string, Map<string, number>>): string[] {
  const reach = new Map<string, Set<string>>();
  for (const from of modules) {
    const seen = new Set<string>();
    const next = [from];
    for (let at = next.pop(); at; at = next.pop()) {
      for (const to of names.get(at)?.keys() ?? []) if (modules.has(to) && !seen.has(to)) { seen.add(to); next.push(to); }
    }
    reach.set(from, seen);
  }
  const loops = [...modules].filter((m) => reach.get(m)!.has(m)).map((m) => [...modules].filter((o) => o === m || reach.get(m)!.has(o) && reach.get(o)!.has(m)).sort().join(' '));
  return [...new Set(loops)].sort();
}

/** A function one part of the engine calls and another defines at link time, so that the first
 *  names nothing above it: the file that declares it, its name, the macro that defines it, what
 *  may not fill it, and whose it is, in words. */
interface Slot { file: string; symbol: string; macro: string; own: RegExp; whose: string; filler: string }
const ACP_SLOT: Slot = { file: 'src-tauri/crates/engine/src/acp/slot.rs', symbol: 'codealong_acp_engine_slot', macro: 'fill_acp_slot', own: /^src-tauri\/crates\/engine\/src\/acp(?:\.rs$|\/)/, whose: 'acp', filler: 'acp_answers.rs' };
const ADAPTERS_SLOT: Slot = { file: 'src-tauri/crates/engine/src/harness/slot.rs', symbol: 'codealong_harness_adapters_slot', macro: 'fill_adapters_slot', own: /^src-tauri\/crates\/engine\/src\/harness(?:\.rs$|\/)/, whose: 'harness', filler: 'adapters.rs' };

/** What's wrong with where a slot is filled (acp/slot.rs `fill_acp_slot!`, harness/slot.rs
 *  `fill_adapters_slot!`) among `files`, each by its name from the repo's root, `tests` the ones
 *  only tests build: a filling outside tests other than the engine's one, and a file but the
 *  slot's own whose code names the function it defines. */
function slotFillings(files: Record<string, string>, tests: Set<string>, slot = ACP_SLOT): string[] {
  const at = slot.file.replace('src-tauri/crates/engine/src/', '');
  const said: string[] = [];
  const filled: string[] = [];
  for (const [file, text] of Object.entries(files)) {
    if (file !== slot.file && new RegExp(`\\b${slot.symbol}\\b`).test(rustRead(text, false))) said.push(`${file} names ${slot.symbol}, which only ${at} does: the engine defines it with ${slot.macro}!.`);
    if (tests.has(file)) continue;
    for (const _ of rustRead(untested(text), false).matchAll(new RegExp(`\\b${slot.macro}\\s*!`, 'g'))) filled.push(file);
  }
  const elsewhere = `A stand-in goes inside a #[cfg(test)] module, never behind a feature, where the linker would take either definition without a word (acp/slot.rs).`;
  if (!filled.length) said.push(`Nothing fills ${slot.whose}'s slot outside tests: the engine does, once, with ${slot.macro}! (${slot.filler}).`);
  else if (filled.length > 1) said.push(`${slot.whose}'s slot is filled ${filled.length} times outside tests (${filled.join(', ')}): once, in the engine. ${elsewhere}`);
  else if (!filled[0].startsWith('src-tauri/crates/engine/src/') || slot.own.test(filled[0])) said.push(`${filled[0]} fills ${slot.whose}'s slot: the engine does, outside ${slot.whose}. ${elsewhere}`);
  return said;
}

/** Where the workspace's manifests give a crate's version more than once. A crate two of them use
 *  has its version in the workspace's table (`[workspace.dependencies]` in src-tauri/Cargo.toml),
 *  and each names it with `workspace = true`. codealong-peer's and codealong-peer-types' manifests
 *  are built by themselves for other devices' apps, so they keep their versions, held to the
 *  table's. An entry is read from its first line, which is where a version is written; one with a
 *  path or a git revision has none. */
function versionsSaidTwice(files: Record<string, string>): string[] {
  const root = 'src-tauri/Cargo.toml';
  const alone = new Set(['src-tauri/peer/Cargo.toml', 'src-tauri/peer/types/Cargo.toml']);
  const table = new Map<string, string>();
  const given = new Map<string, [file: string, version: string][]>();
  const said: string[] = [];
  for (const [file, text] of Object.entries(files)) {
    for (const [section, name, spec] of dependencies(text)) {
      const version = /^"([^"]+)"/.exec(spec)?.[1] ?? /\bversion\s*=\s*"([^"]+)"/.exec(spec)?.[1];
      if (section === 'workspace.dependencies') {
        if (file === root && version) table.set(name, version);
      } else if (version) given.set(name, [...(given.get(name) ?? []), [file, version]]);
    }
  }
  for (const [name, places] of given) {
    const files = [...new Set(places.map(([file]) => file))];
    const ours = table.get(name);
    if (ours === undefined) {
      if (files.length > 1) said.push(`${name} has its version in ${files.join(' and ')}: write it once, in [workspace.dependencies] in ${root}, and name it with \`workspace = true\`.`);
      continue;
    }
    for (const [file, version] of places) {
      if (!alone.has(file)) said.push(`${file} gives ${name} a version: the workspace's table has it, so write \`${name} = { workspace = true }\`, with the features this crate adds.`);
      else if (version !== ours) said.push(`${file} has ${name} at "${version}" and the workspace's table at "${ours}": codealong-peer and codealong-peer-types keep their own versions, the same as the table's.`);
    }
  }
  return said;
}

/** A manifest's dependencies, its workspace's table among them: the section each is under, its
 *  name, and what follows its `=` on its first line, which is where a version is written. */
function dependencies(text: string): [section: string, name: string, spec: string][] {
  const found: [string, string, string][] = [];
  let section = '';
  for (const line of text.split('\n')) {
    const header = /^\[([^\]]+)\]\s*$/.exec(line);
    if (header) section = header[1];
    const entry = /^([A-Za-z0-9_-]+)\s*=\s*(.*)$/.exec(line);
    if (entry && !header && /(^|\.|-)dependencies$/.test(section)) found.push([section, entry[1], entry[2]]);
  }
  return found;
}

/** Which crates depend on codealong-peer, and what codealong-peer-types depends on. What devices
 *  say to each other is plain data in a crate of its own, so that a crate below the engine takes
 *  it without iroh, tokio and the rest of what connects them, which model, core and github each
 *  compiled for it before (half of what each built): only the engine and the app, which connect
 *  devices, depend on codealong-peer. codealong-peer-types stays plain data, which other devices'
 *  apps build too: serde, serde_json and ts-rs. */
function peerDependents(files: Record<string, string>): string[] {
  const connect = new Set(['src-tauri/Cargo.toml', 'src-tauri/crates/engine/Cargo.toml']);
  const types = 'src-tauri/peer/types/Cargo.toml';
  const plain = new Set(['serde', 'serde_json', 'ts-rs']);
  const said: string[] = [];
  for (const [file, text] of Object.entries(files)) {
    for (const [section, name, spec] of dependencies(text)) {
      if (section === 'workspace.dependencies') continue;
      const crate = /\bpackage\s*=\s*"([^"]+)"/.exec(spec)?.[1] ?? name;
      if (crate === 'codealong-peer' && !connect.has(file)) said.push(`${file} depends on codealong-peer: take what devices say from codealong-peer-types, which has none of iroh or tokio. Only the engine and the app connect devices.`);
      if (file === types && !plain.has(crate)) said.push(`${types} depends on ${crate}: it's plain data, which other devices' apps build too, on serde, serde_json and ts-rs alone. What connects devices goes in codealong-peer.`);
    }
  }
  return said;
}

const within = (...homes: string[]) => (file: string) => homes.some((h) => (h.endsWith('/') ? file.startsWith(h) : file === h));

// The parsing is the slow part on a busy Mac; this is against a hang, not a limit on a run.
describe('what the rules are read from', { timeout: 300_000 }, () => {
  it('is a window as its parser reads it: a comment, a string and a label aren’t code', () => {
    const count = (source: string) => uses('made-up.tsx', source);
    // Read, either way of writing it, and taken out of an event; not set, as a made-up event's is.
    expect(count("if (e.metaKey || e?.['ctrlKey']) go();").keys).toBe(2);
    expect(count('const { metaKey, ctrlKey: ctrl } = e;').keys).toBe(2);
    expect(count("window.dispatchEvent(new KeyboardEvent('keydown', { metaKey: true })); init.ctrlKey = true;").keys).toBe(0);
    expect(count("// e.metaKey\nconst label = 'e.ctrlKey'; /* e.metaKey */ type Mods = Pick<KeyboardEvent, 'metaKey'> & { ctrlKey: KeyboardEvent['ctrlKey'] };").keys).toBe(0);
    // A chord written into the call, or some of one, not one from a table.
    expect(count("chordPressed('Cmd+Enter', e); platform.chordPressed(`Cmd+K`, e); chordPressed(`Cmd+${key}`, e);").chords).toBe(3);
    expect(count("chordPressed(CHORDS.send, e); chordPressed(`${QUEUE_CHORDS.seen[0]}`, e); const hint = \"chordPressed('Cmd+K', e)\";").chords).toBe(0);
    // The storage itself, read, handed on or taken out of window; not the word, nor its type.
    expect(count('const kept = localStorage.getItem(k); function store() { return window.localStorage; }').storage).toBe(2);
    expect(count('const { localStorage: store } = window; function f({ localStorage }: Window) { send({ localStorage }); }').storage).toBe(3);
    expect(count("const label = 'Your browser has localStorage disabled.'; const what = { localStorage: 1 };").storage).toBe(0);
    expect(count('type Kept = Pick<typeof window.localStorage, "getItem">; const s: typeof localStorage = other as typeof localStorage;').storage).toBe(0);
    expect(count('const a = <p>Your browser has localStorage disabled.</p>;').storage).toBe(0);
    // A word for whose something is, by itself: not in a sentence, nor what an id says.
    expect(count("const tab = { id: 'mine', label: 'Yours' }; const b = <button title=\"Others\">\n  Mine\n</button>;").whose).toBe(3);
    expect(count("// Mine\nconst says = 'Yours and everyone else’s'; const a = <p>Mine is picked</p>; type T = 'Mine';").whose).toBe(0);
    // A button with an icon alone in it, whichever it is now; not one with words too, nor a Button.
    expect(count('const a = <button>\n  <Icon name="x" />\n</button>; const b = <button>{on ? <Icon name="a" /> : <HeadIcon name="b" />}</button>;').iconButtons).toBe(2);
    expect(count('const a = <button><Icon name="x" /><span>Close</span></button>; const b = <Button icon="x" />; const c = <button>{icon}</button>; const d = <button />;').iconButtons).toBe(0);
    // A glob in a label isn't a comment's start: what follows it is still read.
    expect(count("const a = <p>github.com/owner/*</p>;\nfunction clear() { window.localStorage.clear(); }\nconst b = <i>{/* later */}</i>;").storage).toBe(1);
  });

  it('is Rust as its lexer reads it: comments blanked, strings known for what they are', () => {
    // A place in what's read is the same place in the file.
    const text = 'let a = "x // y"; // one\nlet b = r#"{ "k": 1 }\n}"#; /* two /* in */ it */ let c = \'}\'; let d: &\'a str = "\\"}";\n';
    const gone = (chars: number) => ' '.repeat(chars);
    expect(rustRead(text, true)).toBe(`let a = "x // y"; ${gone(6)}\nlet b = r#"{ "k": 1 }\n}"#; ${gone(21)} let c = '}'; let d: &'a str = "\\"}";\n`);
    expect(rustRead(text, false)).toBe(`let a = "${gone(6)}"; ${gone(6)}\nlet b = r#"${gone(10)}\n "#; ${gone(21)} let c = ' '; let d: &'a str = "${gone(3)}";\n`);
    expect(rustRead("let q = '\\''; let l = 'x: loop {}; let s = b\"{\"; let e = '\\u{7b}';", false)).toBe("let q = '  '; let l = 'x: loop {}; let s = b\" \"; let e = '      ';");
  });

  it('is a Rust file without its test modules, wherever they are', () => {
    const file = 'fn a() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() {\n    }\n}\n\nstruct After;\n#[cfg(all(test, unix))]\nmod unix_tests {\n    fn u() {}\n}\n#[cfg(test)]\nmod fixtures;\n';
    const without = 'fn a() {}\n\n\nstruct After;\n#[cfg(test)]\nmod fixtures;\n';
    expect(untested(file)).toBe(without);
    expect(untested(file.replace(/\n/g, '\r\n'))).toBe(without);
    // A brace in a string in the tests isn't the module's end, nor one in a comment there.
    expect(untested('fn a() {}\n#[cfg(test)]\nmod tests {\n    const J: &str = r#"{\n  "a": 1\n}\n"#;\n    // }\n    fn t() {}\n}\nfn after() {}\n')).toBe('fn a() {}\nfn after() {}\n');
    // An empty one takes nothing after it, and a comment beside either end changes nothing.
    expect(untested('#[cfg(test)]\nmod tests {\n}\nfn after() {\n}\n')).toBe('fn after() {\n}\n');
    expect(untested('fn a() {}\n#[cfg(test)]\n// The tests.\n#[allow(dead_code)]\nmod tests {\n    fn t() {}\n} // tests\nstruct After;\n')).toBe('fn a() {}\n // tests\nstruct After;\n');
    // One inside another module goes too, with its indent.
    expect(untested('mod a {\n    fn f() {}\n    #[cfg(test)]\n    mod tests {\n        fn t() {}\n    }\n}\n')).toBe('mod a {\n    fn f() {}\n}\n');
  });

  it('is the engine without the files only tests build with', () => {
    const src = '../src-tauri/src';
    const files = {
      // One where its `#[path]` says, one beside lib.rs, and one only quoted, in a test.
      [`${src}/lib.rs`]: '#[cfg(test)]\n#[path = "../peer/src/fixtures.rs"]\nmod fixtures;\n// Tests only.\n#[cfg(test)]\nmod wiretypes;\nmod board;\nmod engine;\n#[cfg(not(test))]\nmod live;\n#[cfg(test)]\nmod tests {\n    const QUOTED: &str = "#[cfg(test)] mod engine;";\n}\n',
      // One in the folder of the file that declares it, whatever is beside its attribute.
      [`${src}/board.rs`]: 'mod prs;\n#[cfg(test)] // made-up sessions\nmod fixtures;\n',
      [`${src}/launch/mod.rs`]: '#[cfg(all(unix, test))]\npub(crate) mod stage;\n',
      // And what a file only tests build declares in its turn.
      [`${src}/wiretypes.rs`]: 'mod cases;\n',
      ...Object.fromEntries(['../src-tauri/peer/src/fixtures.rs', `${src}/wiretypes/cases.rs`, `${src}/board/prs.rs`, `${src}/board/fixtures.rs`, `${src}/launch/stage.rs`, `${src}/engine.rs`, `${src}/live.rs`].map((path) => [path, ''])),
    };
    expect([...testOnly(files)].sort()).toEqual(['../src-tauri/peer/src/fixtures.rs', `${src}/board/fixtures.rs`, `${src}/launch/stage.rs`, `${src}/wiretypes.rs`, `${src}/wiretypes/cases.rs`]);
  });

  it('is the real engine read right: brackets that balance, no test left in, the same whatever its line endings', () => {
    // The readers against the code itself. A string or a comment `rustRead` misreads leaves a
    // bracket open, and a test module `untested` misses leaves its tests to be counted as the
    // engine's by every rule below.
    const said: string[] = [];
    const count = (text: string, c: RegExp) => text.match(c)?.length ?? 0;
    for (const [path, text] of Object.entries(rust)) {
      const blanked = rustRead(text.replace(/\r\n/g, '\n'), false);
      const open = [/\{/g, /\(/g, /\[/g].map((c) => count(blanked, c));
      const closed = [/\}/g, /\)/g, /\]/g].map((c) => count(blanked, c));
      if (open.join() !== closed.join()) said.push(`${named(path)}: its brackets don't balance as \`rustRead\` reads it (${open.join()} opened, ${closed.join()} closed): it misreads a string or a comment there.`);
    }
    for (const [path, text] of Object.entries(engine)) {
      if (/#\[(?:\w+::)?test\b/.test(rustRead(untested(text), false))) said.push(`${named(path)} still has a test once its test modules are out: \`untested\` misreads it, or the test is outside a \`#[cfg(test)] mod\`.`);
      if (code(text.replace(/\r?\n/g, '\r\n')) !== code(text)) said.push(`${named(path)} is read differently with other line endings.`);
    }
    expect(said).toEqual([]);
  });

  it('is the engine’s code alone to a rule, laid out any way', () => {
    const names = (rustFile: string) => code(rustFile).match(NAMED)?.length ?? 0;
    // A harness named, in what runs: not in a comment, a message or a test, nor the enum's own.
    expect(names('if s.harness == Harness::Codex { Session::new(Harness::Claude, a, b) } // Harness::Cursor')).toBe(2);
    expect(names('log("h == Harness::Claude"); let h = Harness::from_config(&account.harness);')).toBe(0);
    expect(names('fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() { Harness::Claude; }\n}\n')).toBe(0);
    // A status set, however far a comment pushes its value.
    expect(code(`s.status = /* ${'why '.repeat(80)} */ if live { Status::Working } else { Status::Idle }; if s.status == Status::Idle {}`).match(STATUS)?.length).toBe(1);
    // The same code on one line and on several reads the same, comments and all.
    const arms = ['match (need, h) {', '(Some(Need::Approval), Harness::Claude) => 1,', '(_, Harness::Codex | Harness::Cursor) => 2,', '_ => 3,', '}'];
    expect(code(arms.join('\n    // An arm.\n    '))).toBe(code(arms.join(' ')));
  });

  it('is how many fields a struct has, whatever their types and comments say', () => {
    const file = 'struct Other { a: u8 }\nstruct EngineRoom { x: u8 }\npub struct Engine {\n    /// Not one: a comment.\n    emit: Box<dyn Fn(&Arc<Board>) -> bool + Send>,\n    pub(super) git: HashMap<PathBuf, crate::model::GitInfo>,\n    #[cfg(unix)]\n    last: Option<(Instant, std::io::Result<[u8; 4]>)>,\n}\nimpl Engine { fn new() -> Engine { Engine { emit: e, git: g, last: None } } }\n';
    expect(fieldsOf(file, 'Engine')).toBe(3);
    expect(fieldsOf(file, 'Missing')).toBe(0);
  });

  it('is the first argument curl is run with, where it’s run', () => {
    expect(curlFirst('fn a() { run(crate::http::curl(), &["-q", "-H", "Accept: a; b"], &config); }')).toEqual(['-q']);
    expect(curlFirst('fn a() {\n    run(\n        crate::http::curl(),\n        &[r"-q", "-sS"],\n    );\n}')).toEqual(['-q']);
    expect(curlFirst('fn a() { Command::new(crate::http::curl())\n    .stdin(Stdio::piped())\n    .args(["-q", "-sS"])\n    .spawn(); }')).toEqual(['-q']);
    expect(curlFirst('fn a() { Command::new(http::curl()).arg("-sS").args(["-q"]).spawn(); }')).toEqual(['-sS']);
    expect(curlFirst('fn a() { let args = ["-q"]; Command::new(http::curl()).args(args).spawn(); let b = ["-q"]; }')).toEqual([null]);
  });

  it('is every crate:: module referenced, direct or in a grouped import', () => {
    // Direct paths and grouped `crate::{…}` imports, across lines and comments.
    expect(crateModules('use crate::codex::foo; let x = crate::harness::Adapter; let y = my_crate::claude::z;')).toEqual(['codex', 'harness']);
    expect(crateModules('use crate::{codex, harness};')).toEqual(['codex', 'harness']);
    expect(crateModules('use crate::{\n    // crate::cursor\n    claude::ClaudeCode,\n    config::{self, Config},\n    board as b,\n    self,\n    r#harness::Adapter,\n};')).toEqual(['claude', 'config', 'board', 'harness']);
    // Nested brace groups under a named module only count the top-level module; anonymous nested
    // groups still unpack their entries.
    expect(crateModules('use crate::{foo::{board, codex}, {aside, opencode}};')).toEqual(['foo', 'aside', 'opencode']);
    // Comments, strings and test modules are ignored.
    expect(crateModules('let s = "use crate::{codex, harness};"; // use crate::{board};\n#[cfg(test)]\nmod tests {\n    use crate::{codex, harness};\n}\n')).toEqual([]);
  });

  it('is the name each crate:: reference reaches past its module, and what a module re-exports from below', () => {
    const read = (text: string) => crateItems(rustRead(text, false));
    expect(read('let a = crate::send::Sender::You; crate::send::sent(x); use crate::glance;')).toEqual([['send', 'Sender'], ['send', 'sent'], ['glance', null]]);
    expect(read('use crate::harness::{Answer, Switch};\nuse crate::{send::sent, glance, model::{self, Board}};')).toEqual([
      ['harness', 'Answer'],
      ['harness', 'Switch'],
      ['send', 'sent'],
      ['glance', null],
      ['model', null],
      ['model', 'Board'],
    ]);
    // Across lines, past a raw name, and not in a comment or a string.
    expect(read('fn f(t: Option<&crate::bots::tools::BotTools>) {} // crate::harness::adapter\nlet s = "crate::outbox::Outbox"; crate::r#board::asks_you(q);')).toEqual([['bots', 'tools'], ['board', 'asks_you']]);
    // A module's own re-exports from a crate below, by the names they go by; not one from another
    // engine module, nor one in its tests.
    expect([...fromBelow('glance')].sort()).toEqual(expect.arrayContaining(['About', 'Glance', 'from_codealong', 'header']));
    expect(fromBelow('glance').has('by_codealong')).toBe(false);
    expect(fromBelow('send').has('Sender') && fromBelow('send').has('sent') && !fromBelow('send').has('by_codealong')).toBe(true);
  });

  it('is where a crate’s version is given once for the workspace', () => {
    const root = 'src-tauri/Cargo.toml';
    const sys = 'src-tauri/crates/sys/Cargo.toml';
    const peer = 'src-tauri/peer/Cargo.toml';
    const types = 'src-tauri/peer/types/Cargo.toml';
    const table = '[workspace.dependencies]\nserde = { version = "1", features = ["derive"] }\nsha2 = "0.11"\n\n[lib]\nname = "x"\n';
    const inherits = '[package]\nversion = "0.1.0"\n\n[dependencies]\nserde = { workspace = true }\nsha2 = { workspace = true, optional = true }\nmine = { path = "../mine" }\n';
    expect(versionsSaidTwice({ [root]: table + '\n[dependencies]\ntauri = "2"\n\n[dev-dependencies]\ntauri = { version = "2", features = ["test"] }\n', [sys]: inherits, [peer]: '[dependencies]\nsha2 = "0.11"\n', [types]: '[dependencies]\nserde = { version = "1", features = ["derive"] }\n' })).toEqual([]);
    // A version beside the table's, under a target too; one two manifests each give and the table
    // doesn't have; and codealong-peer's and codealong-peer-types' own, apart from the table's.
    expect(versionsSaidTwice({ [root]: table, [sys]: '[dependencies]\nsha2 = "0.11"\n' })).toHaveLength(1);
    expect(versionsSaidTwice({ [root]: table, [sys]: '[target.\'cfg(target_os = "macos")\'.dependencies]\nserde = { version = "1", features = ["derive"] }\n' })).toHaveLength(1);
    expect(versionsSaidTwice({ [root]: table + '\n[dependencies]\nlibc = "0.2"\n', [sys]: '[build-dependencies]\nlibc = "0.2"\n' })).toHaveLength(1);
    expect(versionsSaidTwice({ [root]: table, [peer]: '[dependencies]\nsha2 = "0.10"\n' })).toHaveLength(1);
    expect(versionsSaidTwice({ [root]: table, [types]: '[dependencies]\nserde = "2"\n' })).toHaveLength(1);
  });

  it('is which crates depend on codealong-peer, and what codealong-peer-types does', () => {
    const root = 'src-tauri/Cargo.toml';
    const engine = 'src-tauri/crates/engine/Cargo.toml';
    const model = 'src-tauri/crates/model/Cargo.toml';
    const types = 'src-tauri/peer/types/Cargo.toml';
    const peer = '[dependencies]\ncodealong-peer = { path = "../../peer" }\n';
    const plain = '[dependencies]\nserde = { version = "1", features = ["derive"] }\nserde_json = "1"\nts-rs = { version = "12.0.1", optional = true }\n';
    expect(peerDependents({ [root]: '[workspace.dependencies]\ncodealong-peer = { path = "peer" }\n\n[dependencies]\ncodealong-peer = { path = "peer" }\n\n[dev-dependencies]\ncodealong-peer = { path = "peer", features = ["ts-bindings"] }\n', [engine]: peer, [model]: '[dependencies]\ncodealong-peer-types = { path = "../../peer/types" }\n', [types]: plain })).toEqual([]);
    // codealong-peer below the engine, for its tests or for one platform or under another name
    // too; and the data crate built on anything more.
    expect(peerDependents({ [model]: peer })).toHaveLength(1);
    expect(peerDependents({ [model]: '[dev-dependencies]\ncodealong-peer = { path = "../../peer" }\n' })).toHaveLength(1);
    expect(peerDependents({ [model]: '[target.\'cfg(windows)\'.dependencies]\npeer = { package = "codealong-peer", path = "../../peer" }\n' })).toHaveLength(1);
    expect(peerDependents({ [types]: plain + 'tokio = "1"\n' })).toHaveLength(1);
  });

  it('is what an engine module names, renamed in a group too, and the loops among some', () => {
    expect(crateItems('use crate::{send as s, glance::{self as g, of}, board};')).toEqual([['send', null], ['glance', null], ['glance', 'of'], ['board', null]]);
    const names = new Map(Object.entries({ a: ['b'], b: ['c'], c: ['b', 'd'], d: [], e: ['e2'], e2: ['a', 'e'] }).map(([m, to]) => [m, new Map(to.map((t) => [t, 1]))]));
    expect(loopsAmong(new Set(names.keys()), names)).toEqual(['b c', 'e e2']);
    // Round only through one that's not among them is no loop among them.
    expect(loopsAmong(new Set(['a', 'b', 'd', 'e']), names)).toEqual([]);
    expect(engineNames().get('server')!.get('engine')).toBeGreaterThan(0);
  });

  it('is where a slot is filled: once outside tests, in the engine, and nowhere by hand', () => {
    const engine = 'src-tauri/crates/engine/src/acp_answers.rs';
    const fills = 'struct A;\ncrate::fill_acp_slot!(A);\n';
    const none = new Set<string>();
    expect(slotFillings({ [engine]: fills }, none)).toEqual([]);
    // A stand-in in a crate's own tests, or in a file only tests build, is the tests'.
    const standIn = 'fn f() {}\n#[cfg(test)]\nmod tests {\n    crate::fill_acp_slot!(StandIn);\n}\n';
    expect(slotFillings({ [engine]: fills, 'src-tauri/crates/acp/src/queue.rs': standIn, 'src-tauri/crates/acp/src/stand_in.rs': fills }, new Set(['src-tauri/crates/acp/src/stand_in.rs']))).toEqual([]);
    // None (a comment or a string isn't one), a second (behind a feature it's outside tests), one in
    // acp, and the function written by hand.
    expect(slotFillings({ [engine]: '// crate::fill_acp_slot!(A);\nlet s = "fill_acp_slot!(A)";\n' }, none)).toHaveLength(1);
    expect(slotFillings({ [engine]: fills, 'src-tauri/crates/acp/src/lib.rs': '#[cfg(feature = "in-tests")]\nmod stand_in {\n    crate::fill_acp_slot!(StandIn);\n}\n' }, none)).toHaveLength(1);
    expect(slotFillings({ 'src-tauri/crates/engine/src/acp/queue.rs': fills }, none)).toHaveLength(1);
    expect(slotFillings({ [engine]: fills, 'src-tauri/crates/engine/src/serve.rs': "#[unsafe(no_mangle)]\nfn codealong_acp_engine_slot() -> &'static dyn Above { &A }\n" }, none)).toHaveLength(1);
    // The adapters' is held the same, by its own names: acp's filling isn't one of it.
    const lists = 'static ADAPTERS: [&dyn Adapter; 0] = [];\ncrate::fill_adapters_slot!(ADAPTERS);\n';
    expect(slotFillings({ 'src-tauri/crates/engine/src/adapters.rs': lists }, none, ADAPTERS_SLOT)).toEqual([]);
    expect(slotFillings({ [engine]: fills }, none, ADAPTERS_SLOT)).toHaveLength(1);
    expect(slotFillings({ 'src-tauri/crates/engine/src/harness/caps.rs': lists }, none, ADAPTERS_SLOT)).toHaveLength(1);
  });

  it('measures cognitive complexity accurately: flat matches stay low, nested branches compound', () => {
    // Rust: flat 4-arm match scores 1; nested if inside for inside match compounds; else-if adds 1; test mod ignored.
    const flatMatch = 'fn parse(s: &str) -> u8 { match s { "a" => 1, "b" => 2, "c" => 3, _ => 0 } }';
    expect(rustCognitive(flatMatch)).toEqual({ parse: 1 });
    const nestedRust = [
      'fn work(xs: &[i32]) {',
      '    for x in xs {', // +1 (nest 0->1)
      '        if *x > 0 && *x < 10 {', // +2 (nest 1->2), +1 (&&)
      '            if *x == 5 || *x == 6 && *x != 7 {}', // +3 (nest 2->3), +1 (||), +1 (&&)
      '        } else if *x < 0 {', // +1 (else if)
      '        } else {}', // +1 (else)
      '    }',
      '}',
      '#[cfg(test)] mod tests { fn huge() { if a { if b { if c {} } } } }',
    ].join('\n');
    expect(rustCognitive(nestedRust)).toEqual({ work: 11 });
    // TS: flat switch scores 1; nested if + ternary + logical switch compound; arrow callbacks nest;
    // mixed-precedence logical runs count in expression order; forwardRef/memo wrappers stay covered.
    const tsSample = [
      'export function dispatch(k: string) { switch (k) { case "a": return 1; case "b": return 2; default: return 0; } }',
      'export const run = (xs: number[]) => {',
      '  for (const x of xs) {', // +1 (nest 0->1)
      '    if (x > 0 && x < 10) {', // +2 (nest 1->2), +1 (&&)
      '      return x === 5 ? 1 : 0;', // +3 (ternary at nest 2)
      '    } else if (x < 0) {', // +1
      '      return -1;',
      '    }',
      '  }',
      '  return 0;',
      '};',
      'export const mixedLogic = (a: boolean, b: boolean, c: boolean, d: boolean) => a || b && c || d;', // 3 runs: ||, &&, ||
      'export const WrappedRef = forwardRef<HTMLDivElement, { ok: boolean }>(function WrappedRef(props, ref) { return props.ok ? ref : null; });',
      'export const WrappedMemo = React.memo(React.forwardRef((props: { ok: boolean }, ref) => { if (props.ok) return ref; return null; }));',
    ].join('\n');
    expect(uses('sample.tsx', tsSample).complexity).toEqual({
      dispatch: 1,
      run: 8,
      mixedLogic: 3,
      WrappedRef: 1,
      WrappedMemo: 1,
    });
    // TS: both `as` casts and angle-bracket `<T>(...)` type assertions in `.ts` files stay covered.
    const tsCasts = [
      'type Pred = (x: boolean) => boolean;',
      'const byAs = ((x: boolean) => { if (x) return true; return false; }) as Pred;',
      'const byAngle = <Pred>((x: boolean) => { if (x) return true; return false; });',
    ].join('\n');
    expect(uses('casts.ts', tsCasts).complexity).toEqual({ byAs: 1, byAngle: 1 });
    // Rust: struct-pattern and tuple-pattern `if let` score identically (pattern braces don't consume nesting).
    const structPat = 'fn s(x: S) { if let S::Ready { n } = x { if n > 0 {} } }';
    const tuplePat = 'fn t(x: S) { if let S::Ready(n) = x { if n > 0 {} } }';
    expect(rustCognitive(structPat)).toEqual({ s: 3 });
    expect(rustCognitive(tuplePat)).toEqual({ t: 3 });
    // Rust: inline `if`/`else` inside a loop iterator preserves the enclosing loop's header nesting.
    const inlineLoop = 'fn inline_it(cond: bool, a: &[bool], b: &[bool]) { for x in if cond { a } else { b } { if *x {} } }';
    const localLoop = 'fn local_it(cond: bool, a: &[bool], b: &[bool]) { let it = if cond { a } else { b }; for x in it { if *x {} } }';
    expect(rustCognitive(inlineLoop)).toEqual({ inline_it: 5 });
    expect(rustCognitive(localLoop)).toEqual({ local_it: 5 });
    // Rust: zero-arg closures `||` do not add boolean-OR points, while binary `||` (including `r#move || b`) does.
    const closuresVsOr = [
      'fn closures(x: Option<i32>, a: bool, b: bool) -> i32 {',
      '    let f = move || 1;',
      '    let _ = x.unwrap_or_else(|| 0);',
      '    if a || b { f() } else { 0 }', // +1 (if), +1 (||), +1 (else) = 3
      '}',
      'fn raw_ident_or(r#move: bool, b: bool) -> bool { r#move || b }',
    ].join('\n');
    expect(rustCognitive(closuresVsOr)).toEqual({ closures: 3, raw_ident_or: 1 });
    // Rust: const-generic `{ 1 << 2 }` does not leave angle depth stuck and hide following functions.
    const constGeneric = 'struct Flags<const N: usize>; impl Flags<{ 1 << 2 }> { fn one(&self) { if true {} } } fn after() { if true {} }';
    expect(rustCognitive(constGeneric)).toEqual({ 'Flags<{ 1 << 2 }>::one': 1, after: 1 });
    // Rust: brace-delimited item macros like `calls! { … }` stay covered, while `macro_rules!` definitions stay skipped.
    const callsMacro = [
      'macro_rules! calls { ($($t:tt)*) => {}; }',
      'calls! { fn merge_pr(c, ok: bool) -> bool { if ok { if true { return true; } } false } }',
    ].join('\n');
    expect(rustCognitive(callsMacro)).toEqual({ merge_pr: 3 });
    // Rust: standalone #[cfg(test)] items are excluded, and methods are qualified by impl/trait.
    const qualifiedRust = [
      'struct A; struct B; trait Run { fn run(&self); }',
      'impl A {',
      '    #[cfg(test)] pub fn test_only(&self) { if a { if b { if c {} } } }',
      '    pub fn run(&self) { if a {} }',
      '}',
      'impl B { pub fn run(&self) { if a { if b {} } } }',
      'impl Run for A { fn run(&self) { if a { if b { if c {} } } } }',
      '#[cfg(all(unix, test))] impl B { fn helper(&self) { if a { if b {} } } }',
    ].join('\n');
    expect(rustCognitive(qualifiedRust)).toEqual({
      'A::run': 1,
      'B::run': 3,
      '<A as Run>::run': 6,
    });
  });
});

describe('the windows', { timeout: 300_000 }, () => {
  const files = () => Object.keys(inWindows());

  it('match keys through platform.ts, not by reading metaKey or ctrlKey', () => {
    // Only the physical global-shortcut recorder (shortcutRecord.ts) and the terminal's raw VT
    // modifier encoding (terminal/keys.ts `modsOf`) read physical modifier flags directly.
    const allowed: Record<string, number> = {
      'src/shortcutRecord.ts': 18,
      'src/ui/terminal/keys.ts': 2,
    };
    const found = counted(files(), within('src/platform.ts'), (file) => inWindows()[file].keys);
    expect(drift(found, allowed, 'A key is matched with chordPressed, held or cmd (src/platform.ts), which press it as the platform has it: ⌘ on macOS is Ctrl on Linux.')).toEqual([]);
  });

  it('keep a chord in a table, not in the call that matches it', () => {
    // A chord written into the call that matches it (`chordPressed('Cmd+Enter', e)`) is a copy
    // of its own. Nothing holds it to the table the menus, the strip and the other windows show
    // and press that chord from, so the two can drift apart, and a chord that's nowhere else
    // isn't in platform.test.ts's list of the ones that must stay apart on Linux.
    const allowed: Record<string, number> = {};
    const found = counted(files(), within('src/platform.ts'), (file) => inWindows()[file].chords);
    expect(drift(found, allowed, "An action's chord goes in menus.ts `CHORDS` (a PR's in `PR_CHORDS`, the queue's in queue.ts `QUEUE_CHORDS`) and is matched by its name there; a new one also goes in platform.test.ts's list.")).toEqual([]);
  });

  it('remember things through stored.ts', () => {
    const allowed: Record<string, number> = {};
    const found = counted(files(), within('src/stored.ts'), (file) => inWindows()[file].storage);
    expect(drift(found, allowed, 'What a window remembers goes through src/stored.ts (`useStored`, `readStored`, `writeStored`), which reads a value that can be missing or unreadable and keeps each key written one way.')).toEqual([]);
  });

  it('say whose rows a list shows in whose.ts’s words', () => {
    // PRs said Yours and put All first while Sessions said Mine and put it last, each list having
    // written its own.
    const allowed: Record<string, number> = {};
    const found = counted(files(), within('src/whose.ts'), (file) => inWindows()[file].whose);
    expect(drift(found, allowed, 'Whose rows a list shows is ListBar.tsx `Whose`, and a heading over them has its word from src/whose.ts `WHOSE_WORDS`, so every list says it alike.')).toEqual([]);
  });

  it('draw a button that’s an icon alone with IconButton', () => {
    // Twenty-five of them had a style each, in four colors and three shapes under the pointer
    // (2027-01-01). What's left isn't one: it's filled, raised or in a chip at rest, or it's half
    // of a button with words.
    const allowed: Record<string, number> = {
      // Send, and what stands in its place.
      'src/ui/AwayBox.tsx': 1,
      'src/ui/BotFace.tsx': 1,
      'src/ui/NewSession.tsx': 1,
      'src/ui/PrBox.tsx': 1,
      'src/ui/SendButton.tsx': 5,
      'src/ui/TeamThread.tsx': 1,
      'src/ui/TeammateSession.tsx': 1,
      // Over a picture or a call, raised off it, and a file shown by its icon.
      'src/ui/Call.tsx': 2,
      'src/ui/Listening.tsx': 2,
      'src/ui/SentFiles.tsx': 1,
      'src/ui/filePreview/FileViews.tsx': 2,
      // The × in a chip, and on a thumbnail's corner.
      'src/ui/DescriptionEditor.tsx': 2,
      'src/ui/Meeting.tsx': 1,
      'src/ui/primitives/chips.tsx': 1,
      // The ⌄ of a split button, and a head's own (PanelHead.tsx), sized with its keys.
      'src/ui/Hotkey.tsx': 1,
      'src/ui/Inspector.tsx': 1,
      'src/ui/MergeBox.tsx': 1,
      'src/ui/PanelHead.tsx': 3,
      'src/ui/QuickStart.tsx': 1,
      // A group's ⌄, which shows with its row, and the mark on suggested replies.
      'src/ui/LaneRow.tsx': 1,
      'src/ui/SuggestedReplies.tsx': 1,
    };
    const found = counted(files(), within(), (file) => inWindows()[file].iconButtons);
    expect(drift(found, allowed, 'A button that’s an icon alone is primitives.tsx `IconButton`, which looks and hovers as every other does; its `className` gives it a size and a place.')).toEqual([]);
  });
});

describe('the engine', { timeout: 300_000 }, () => {
  // A harness's own module, and the one that hands out the adapters; codealong-peer only
  // defines the names.
  const harnesses = (file: string) => /^src-tauri\/(?:src|crates\/engine\/src)\/(claude|codex|cursor|antigravity|opencode|aside|acp|harness|adapters)$/.test(moduleOf(file)) || file.startsWith('src-tauri/peer/');

  it('asks the adapter instead of naming a harness outside its module', () => {
    // Every harness named, which is more than every decision made by one: what a branch looks
    // like depends on how it's laid out, and a name doesn't. The ones here that decide nothing
    // (a reader in board/ making its own harness's sessions) are in the list with the rest.
    const allowed: Record<string, number> = {};
    const found = inEngine(NAMED, harnesses);
    expect(drift(found, allowed, "Nothing outside a harness's module decides by which harness something is, and naming one is where that starts: ask `harness::adapter(session.harness)` or `harness::of(account)`, with a method in the adapter's capability for what differs (.claude/rules/adding-a-harness.md).")).toEqual([]);
  });

  it('keeps on Adapter itself what every caller needs of a harness, and the rest in its capability', () => {
    // Adapter extends a trait a capability (harness/<capability>.rs), each named for what asks for
    // it. Its own methods are the ones every caller needs of any harness, and the ones that
    // haven't moved into their capability yet, so their number only goes down.
    const found = { 'src-tauri/crates/engine/src/harness.rs': [...bodyOf(engineFiles['src-tauri/crates/engine/src/harness.rs'] ?? '', /\bpub trait Adapter\b/).matchAll(/\bfn \w+/g)].length };
    const allowed = { 'src-tauri/crates/engine/src/harness.rs': 20 };
    expect(drift(found, allowed, "Adapter's own methods are what every caller needs of any harness: a new method goes in the capability it's for (harness/<capability>.rs; .claude/rules/adding-a-harness.md says which), or, for one that file lists as not a trait yet, on Adapter beside its others with this number raised.")).toEqual([]);
  });

  it('keeps a subsystem’s state in a struct of its own, not in more fields on Engine', () => {
    // One struct held everything the engine's thread knows, and each subsystem added its own few:
    // the fields say nothing of which belong together, and any method can write any of them.
    const file = 'src-tauri/crates/engine/src/engine.rs';
    const found = { [file]: fieldsOf(engineFiles[file] ?? '', 'Engine') };
    const allowed = { [file]: 109 };
    expect(drift(found, allowed, "Engine's fields only go down: what a subsystem keeps is a struct of its own in a module of its own, with on_* methods the engine calls, as GhPoll (ghpoll.rs) is, and one field here. What goes with a subsystem that has its struct goes in that.")).toEqual([]);
  });

  it('sets a session’s status in board’s rules', () => {
    // An assignment to a `status` whose value names a `Status`, however it's worked out
    // (`s.status = if … { Status::Unread } else { … }`).
    const allowed: Record<string, number> = {};
    // The board's rules below the engine (codealong-core's board.rs) are its rules too.
    const found = inEngine(STATUS, (file) => ['src-tauri/crates/engine/src/board', 'src-tauri/crates/core/src/board'].includes(moduleOf(file)));
    expect(drift(found, allowed, "A session's status is one of the model's rules, which board.rs and board/ hold as pure functions with tests: give the rule what it needs to decide, rather than setting the status after it.")).toEqual([]);
  });

  it('keeps curl from reading ~/.curlrc wherever it is handed a key', () => {
    // A sign-in goes to curl as its config, never on a command line, and `-q`, first, keeps curl
    // from reading ~/.curlrc too, where a `trace` would write it to a file (http.rs, whose own
    // test sees the arguments as they're passed). Two of the three other places that run curl
    // had left it out. Arguments that aren't written where curl is run fail too: nothing then
    // says `-q` is first.
    const said: string[] = [];
    for (const [path, text] of Object.entries(engine)) {
      for (const first of curlFirst(text)) {
        if (first === null) said.push(`${named(path)} runs curl with arguments this can't see where it's run: write them there, \`-q\` first, so curl doesn't read ~/.curlrc (http.rs).`);
        else if (first !== '-q') said.push(`${named(path)} runs curl with ${first} first: \`-q\` comes first, so curl doesn't read ~/.curlrc (http.rs).`);
      }
    }
    expect(said).toEqual([]);
  });

  it('starts every program through os::procs::spawn', () => {
    // On macOS a program started while another's pipes are being made is given them, and the other
    // can wait for the end of its input as long as the first runs (os/procs/start.rs): one start
    // that takes no turn undoes it for all. `.status()` and `.output()` start one too, counted
    // where they're called on the command as it's made (a response has a `status()` of its own).
    const STARTS = /\.\s*spawn\(\s*\)|\bCommand::new\([^;]*?\.\s*(?:status|output)\(\s*\)/g;
    expect('Command::new(a).arg("b").spawn(); cmd\n    .spawn()?; Command::new(a)\n    .arg(b)\n    .status()'.match(STARTS)?.length).toBe(3);
    expect('std::thread::spawn(f); builder.spawn(move || f()); procs::spawn(&mut cmd)?; let r = get(a); r.status()'.match(STARTS)).toBe(null);
    const found = inEngine(STARTS, (file) => /\/os\/procs\/(?:start|windows)\.rs$/.test(file));
    expect(drift(found, {}, 'Start it with `os::procs::spawn(&mut cmd)`, then `wait()` or `wait_with_output()`, so that no program is given the pipes of another started beside it.')).toEqual([]);
  });

  it('uses os::in_tests() instead of cfg!(test) outside os/', () => {
    // `cfg!(test)` turns false inside dependency crates during `cargo test`, which would disable
    // test isolation guards (ledger, stops log, prices, lockfiles) once modules move into crates.
    const found = inEngine(/\bcfg!\s*\(\s*test\s*\)/g, (file) => file.endsWith('/os/mod.rs'));
    expect(drift(found, {}, 'Use `crate::os::in_tests()` instead of `cfg!(test)` so test isolation guards stay active across workspace crates.')).toEqual([]);
  });

  it('keeps platform cfg(unix/windows/target_os) conditions inside os/', () => {
    // Production code compiles on every OS and branches via `os::current()` / `os::is_macos()`
    // / `os::is_windows()`, leaving compile-time OS selection exclusively under `os/`.
    const found = inEngine(/(?:#\[\s*cfg\s*\(|cfg!\s*\()[^)]*\b(?:unix|windows|target_os|target_family)\b/g, (file) => /\/os\//.test(file));
    expect(drift(found, {}, 'Move platform-specific code into `os/` or branch on `crate::os::current()` so every OS path compiles and tests everywhere.')).toEqual([]);
  });

  it('finds the checkout at run time, including in tests that write fixtures', () => {
    const found: Record<string, number> = {};
    for (const [path, text] of Object.entries({ ...rust, ...buildScripts })) {
      // The unused constant asks Cargo to rebuild on a checkout change. Nothing gets to read
      // the folder from it (including through a public constant re-exported from a dependency).
      const code = rustRead(text, true).replace(/const _CHECKOUT: Option<&str> = option_env!\("CODEALONG_CHECKOUT"\);/g, '');
      const hits = code.match(/\b_CHECKOUT\b|\b(?:option_)?env\s*!\s*[(\[{]\s*(?:r#*)?"(?:CARGO_MANIFEST_(?:DIR|PATH)|CODEALONG_CHECKOUT)"/g)?.length ?? 0;
      if (hits) found[named(path)] = hits;
    }
    expect(drift(found, {}, 'Read CARGO_MANIFEST_DIR at run time (crate::fixtures::manifest_dir() in engine and desktop tests). A compiled path can send reads and writes to another worktree.')).toEqual([]);
  });

  it('reads what a build is only in the binaries’ entry points, first thing', () => {
    // relaunch.sh builds with each new commit in `CODEALONG_COMMIT`, and cargo compiles again
    // whatever read it: read in a library, a relaunch after a change to the windows alone compiled
    // the whole engine and the desktop library again. The entry points hand both to the engine
    // (build_info.rs `set_built`) before anything asks; a build script that names one would make
    // its package's library depend on it all the same.
    const READ = /\b(?:option_)?env!\s*\(\s*"CODEALONG_(?:COMMIT|RELEASE)"/g;
    const entries = ['src-tauri/src/main.rs', 'src-tauri/crates/engine/src/bin/codealong-engine.rs'];
    const preview = Object.entries(engineFiles).filter(([, text]) => /env!\s*\(\s*"CODEALONG_PREVIEW_STATE"/.test(rustRead(text, true)));
    expect(preview.map(([path]) => path)).toEqual([entries[1]]);
    const found = inEngine((text) => rustRead(untested(text), true).match(READ)?.length ?? 0, within(...entries));
    for (const [path, text] of Object.entries(buildScripts)) {
      const hits = rustRead(text, true).match(/CODEALONG_(?:COMMIT|RELEASE)\b/g)?.length ?? 0;
      if (hits) found[named(path)] = hits;
    }
    expect(drift(found, {}, 'Only the binaries’ entry points read `CODEALONG_COMMIT` and `CODEALONG_RELEASE` at compile time: ask `build_info::built_commit()` or `build_info::is_release_build()`.')).toEqual([]);
    // Each entry point hands both over in the first statement of its `main`, so nothing can ask
    // before (a release build that didn't would never update itself).
    for (const file of entries) {
      const text = rustRead(untested(engineFiles[file]), true);
      const body = text.indexOf('fn main() {');
      const first = text.slice(body, text.indexOf(';', body));
      expect([file, body >= 0 && /env!\s*\(\s*"CODEALONG_RELEASE"/.test(first) && /env!\s*\(\s*"CODEALONG_COMMIT"/.test(first) && /build_info::set_built\(/.test(first)]).toEqual([file, true]);
    }
  });

  it('keeps crate::<harness>:: references inside harness modules', () => {
    // Calling directly into a harness submodule bypasses `harness::Adapter` and blocks splitting
    // harnesses into their own crate. Existing sites are pinned so they only burn down.
    const allowed: Record<string, number> = {
      // These two stay. Settings' two Aside fields (`asideInstalled`, `asideProfiles`) are Aside's
      // by name on the wire, and Aside isn't an account to ask an adapter by: `aside::is_installed`
      // and `aside::profiles` read its own files (`~/.aside`), so they don't go down with the
      // browser's data in chrome.rs, and a method with one harness filling it says less than the
      // two names do.
      'src-tauri/crates/engine/src/settings.rs': 2,
    };
    const harnessMods = new Set(['claude', 'codex', 'cursor', 'antigravity', 'opencode', 'aside']);
    const found = inEngine((text) => crateModules(text).filter((m) => harnessMods.has(m)).length, harnesses);
    expect(drift(found, allowed, 'Route through `crate::harness::Adapter` instead of importing a harness module directly (`crate::<harness>::`).')).toEqual([]);
  });

  it('keeps engine core layers (model -> config -> board -> harness) free of new upward edges', () => {
    // Core layering target: `model` (0) -> `config` (1) -> `board` (2) -> `harness` (3).
    // Upward references (`fromLayer < toLayer`) form the engine's SCC and are pinned so no new
    // cycle edges are added while the remaining ones are severed.
    const rank = new Map([['model', 0], ['config', 1], ['board', 2], ['harness', 3]]);
    const found: Record<string, number> = {};
    for (const [path, text] of Object.entries(engine)) {
      const file = named(path);
      const m = /^src-tauri\/crates\/engine\/src\/(model|config|board|harness)(?:\.rs|\/)/.exec(file);
      if (!m) continue;
      const from = m[1];
      const fromRank = rank.get(from)!;
      for (const to of crateModules(text)) {
        const toRank = rank.get(to);
        if (toRank !== undefined && fromRank < toRank) {
          const edge = `${from} -> ${to}`;
          found[edge] = (found[edge] ?? 0) + 1;
        }
      }
    }
    const allowed: Record<string, number> = {};
    expect(drift(found, allowed, 'Core engine layers flow downward only (`model` <- `config` <- `board` <- `harness`): move shared types down or pass callbacks/traits instead of adding an upward edge.')).toEqual([]);
  });

  it('keeps the engine’s floor, the harness interface among it, from naming the engine above it', () => {
    // Most of the engine's modules name each other round in one loop, where nothing can be read,
    // tested or moved by itself. These are out of it: each names only the others here and the
    // crates below. The one that matters most is the harness interface (harness.rs and harness/:
    // `Adapter`, its traits, and finding a session's or an account's), which most of the engine asks
    // a harness through: naming what's above it, it held 27 of the 130 that were in the loop there by
    // itself (2027-01-01). A type a trait's method takes or gives is beside that trait, and the
    // module that has the work of it re-exports it (`pub use crate::harness::sides::Recipe`); the
    // adapters come in through a slot (harness/slot.rs), which adapters.rs fills. A module that
    // comes to name nothing above goes in the list; one never leaves it.
    const floor = new Set([
      'accountpoll', 'acp', 'analytics', 'archived', 'artifacts', 'autosnooze', 'barfeed', 'began', 'board',
      'boards', 'build_info', 'bysession', 'chatter', 'chrome', 'chrometabs', 'cleanup', 'cliversion',
      'clones', 'cycle', 'decisions', 'deploys', 'detect', 'devicekey', 'dismissed', 'ear', 'echo', 'emblems',
      'exhausted', 'ghpoll', 'git', 'github', 'harness', 'held', 'hygiene', 'improve_model', 'incognito',
      'insights', 'install', 'jev', 'ledger', 'load', 'mcp', 'model', 'open_http', 'orgavatars', 'origins',
      'prasks', 'prdiff', 'previews', 'prlinks', 'providerflags', 'prpictures', 'pulse', 'repos', 'resets',
      'reusable', 'routelog', 'rule', 'runcode', 'search', 'sentfile', 'session_env', 'setup', 'shared',
      'shown', 'side', 'signin', 'signinrun', 'skills', 'snoozewhen', 'sounds', 'stance', 'starting',
      'starts', 'state', 'stops', 'suggestions', 'tags', 'tailnet', 'teamfile', 'terminal', 'todojev',
      'todos', 'traffic', 'training', 'turns', 'usage', 'views', 'windowfeed', 'worktree',
    ]);
    const gone = [...floor].filter((m) => !engineModule(m));
    expect(gone, 'These engine modules are gone: take them out of the floor’s list.').toEqual([]);
    const allowed: Record<string, number> = {};
    expect(drift(namesAbove((m) => floor.has(m), (m) => floor.has(m)), allowed, 'A module of the engine’s floor names only what’s below it: put a type beside the trait that gives it (src-tauri/crates/engine/src/harness/), take a helper down to where its kind is, or hand in what it has to call, rather than naming an engine module above.')).toEqual([]);
    // Nor round among themselves: one that the interface named, and that asks it for a harness, as
    // most here do, would be a loop again with nothing above it named. These few are left.
    const loops = ['decisions ledger', 'incognito origins', 'runcode terminal'];
    expect(loopsAmong(floor, engineNames()), 'Modules of the floor that name each other round: take what one wants of the other down to where its kind is. A loop that’s gone comes out of the list.').toEqual(loops);
  });

  it('keeps the server, the snapshots and the made-up Mac on top of the engine', () => {
    // serve.rs runs the engine, server.rs answers the command and the app, and calls.rs is the table
    // of what a window asks, over nearly every feature there is: they name what they
    // run, so a feature that names one of them back is round in the loop with all of it. What it
    // wanted of them is somewhere below (`build_info::same_build`, `os::sock::hung_up`).
    const top = [
      'serve', 'server', 'calls', 'snapshot', 'fixture', 'cli', 'adapters', 'acp_answers',
      // What only those run: automations that drive the engine through its handle, and the like.
      'asknotify', 'changes', 'hibernate', 'limits', 'newfolder', 'rerequest', 'retention', 'reviewdone', 'unread',
    ];
    const allowed: Record<string, number> = {
      // Claude Code's hooks run in the command, which asks the server as its client, and nothing
      // in the engine names claude/ but adapters.rs.
      'claude -> server': 3,
    };
    expect(drift(namesAbove((m) => !top.includes(m), (m) => !top.includes(m)), allowed, 'The server runs the engine and isn’t called by it: move what the two share below both.')).toEqual([]);
  });

  it('keeps the command a client: nothing but it and the entry points names cli', () => {
    // cli.rs and cli/ are the `codealong` command: its words, its request to the server and what
    // it prints. What the server decides (who a caller is, `account check`'s answer, a session's
    // browser pages) is the engine's, which the command asks the server for or, with none, runs
    // itself. The server called into the command for four of them, so its rules lived in a
    // client. Counted: `crate::cli` in the engine, `codealong_engine::cli` beyond it.
    const OUTSIDE = /\bcodealong_engine\s*::\s*cli\b/g;
    const count = (text: string) => crateModules(text).filter((m) => m === 'cli').length + (code(text).match(OUTSIDE)?.length ?? 0);
    const entry = 'src-tauri/crates/engine/src/bin/codealong-engine.rs';
    // The pattern sees what it counts: the command's entry point runs it.
    expect(count(engineFiles[entry])).toBe(1);
    const found = inEngine(count, within('src-tauri/crates/engine/src/cli.rs', 'src-tauri/crates/engine/src/cli/', entry));
    expect(drift(found, {}, 'The server doesn’t call into the command: move what it decides to the engine module that owns it (caller.rs has who a caller is), which the command then asks for.')).toEqual([]);
  });

  it('keeps the model from naming feature modules, whose wire types go down into codealong-model', () => {
    // Nearly every module uses `model`, so a Board that named types of the feature modules (todos,
    // schedules, bots…) made it depend on all of them. Board is codealong-model's now
    // (src-tauri/crates/model/src/board.rs), which can't name the engine's modules at all, with
    // their wire types beside it, a module an area, which the engine's modules re-export where
    // they were. This keeps the engine's model.rs, which re-exports Board, from growing one that
    // does. A name lib.rs re-exports from a crate below the engine (`pub use codealong_…`) is
    // below already, and the core layers are the rule above's.
    const below = belowTheEngine();
    expect([...below].filter((m) => ['config_types', 'terminals', 'irohnet', 'util'].includes(m)).sort()).toEqual(['config_types', 'irohnet', 'terminals', 'util']);
    const core = new Set(['model', 'config', 'board', 'harness']);
    const found: Record<string, number> = {};
    for (const to of crateModules(engineFiles['src-tauri/crates/engine/src/model.rs'])) {
      if (!below.has(to) && !core.has(to)) found[`model -> ${to}`] = (found[`model -> ${to}`] ?? 0) + 1;
    }
    const allowed: Record<string, number> = {};
    expect(drift(found, allowed, 'model.rs names the type where codealong-model has it (`codealong_model::<area>::…`): move a feature’s wire types down into src-tauri/crates/model rather than naming its engine module.')).toEqual([]);
  });

  it('keeps launch’s stage, and the hooks that ask it, there for every crate’s tests', () => {
    // The tests of a crate above launch's (codealong-core's), the engine's, start terminals
    // through it on its stage (launch/stage.rs), which answers for the Mac. `cfg(test)`
    // is only for the tests of launch's own crate: a hook gated on it alone would be gone from
    // theirs, and a test there would run the program it meant to answer for (hang up a made-up
    // pid, say). So each is gated on `in-tests` too, which those crates' tests turn on.
    const found: Record<string, number> = {};
    for (const [path, text] of Object.entries(rust)) {
      const file = named(path);
      if (!/^src-tauri\/crates\/\w+\/src\/launch(?:\.rs$|\/)/.test(file)) continue;
      const lines = text.split('\n');
      const hooks = lines.filter((line, i) => line.trim() === '#[cfg(test)]' && /\bstage\b/.test(lines[i + 1] ?? '')).length;
      if (hooks) found[file] = hooks;
    }
    expect(found, 'Gate it #[cfg(any(test, feature = "in-tests"))], as the others are.').toEqual({});
  });

  it('keeps acp from naming the engine above it', () => {
    // acp (acp.rs and acp/, with acp/adapter.rs, the trait it asks a harness's adapter through) is
    // to go down into a crate of its own between codealong-core and the engine, which calls it as
    // now. A crate there can't name the engine's modules, so each reference up is cut first, inside
    // the engine: data down into codealong-core, delivery up into the engine, and what acp has to
    // ask of the harnesses and of a message's reader through a way the engine hands it. This counts
    // what's left, in acp's code and in its tests apart, module by module, and keeps a new one from
    // coming. A name a module only re-exports from a crate below (`pub use codealong_…`) is named
    // where it is, below: `crate::glance::About` is codealong-peer's. What acp asks the harnesses'
    // adapters it asks through acp/slot.rs, in `Acp` (acp/adapter.rs) and plain data.
    const below = new Set([...belowTheEngine(), 'model', 'acp']);
    const reexported = new Map<string, Set<string>>();
    const tally = (src: string) => {
      const counts: Record<string, number> = {};
      for (const [m, item] of crateItems(src)) {
        if (below.has(m) || !engineModule(m)) continue;
        if (!reexported.has(m)) reexported.set(m, fromBelow(m));
        if (item && reexported.get(m)?.has(item)) continue;
        counts[`acp -> ${m}`] = (counts[`acp -> ${m}`] ?? 0) + 1;
      }
      return counts;
    };
    const found: Record<string, number> = {};
    const inTests: Record<string, number> = {};
    for (const [file, text] of Object.entries(engineFiles)) {
      if (!/^src-tauri\/crates\/engine\/src\/acp(?:\.rs$|\/)/.test(file)) continue;
      const [own, all] = [tally(rustRead(untested(text), false)), tally(rustRead(text, false))];
      for (const [edge, n] of Object.entries(own)) found[edge] = (found[edge] ?? 0) + n;
      for (const [edge, n] of Object.entries(all)) if (n > (own[edge] ?? 0)) inTests[edge] = (inTests[edge] ?? 0) + n - (own[edge] ?? 0);
    }
    const allowed: Record<string, number> = {};
    const allowedInTests: Record<string, number> = {
      'acp -> actions': 1,
      'acp -> antigravity': 2,
      'acp -> claude': 10,
      'acp -> codex': 15,
      'acp -> engine': 6,
      'acp -> handoff': 2,
      'acp -> harness': 10,
      'acp -> idle': 10,
      'acp -> origins': 1,
      'acp -> outbox': 5,
      'acp -> reconnect': 10,
      'acp -> send': 17,
      'acp -> start': 4,
      'acp -> wakeask': 1,
    };
    expect(drift(found, allowed, 'acp names only what’s below it: take data down into codealong-core, move delivery up into the engine, or ask through what the engine hands acp, rather than naming an engine module.')).toEqual([]);
    expect(drift(inTests, allowedInTests, 'acp’s tests name only what’s below it: a test that needs the engine around acp goes beside the engine module it composes with.')).toEqual([]);
  });

  it('gives a crate’s version once for the workspace', () => {
    // Nine manifests each wrote the version of serde, ts-rs and a dozen more. They agreed, and
    // nothing held them to: two that part are two builds of the crate, in every build after.
    expect(versionsSaidTwice(Object.fromEntries(Object.entries(manifests).map(([path, text]) => [named(path), text])))).toEqual([]);
  });

  it('keeps codealong-peer to the crates that connect devices', () => {
    // model, core and github named only codealong-peer's plain data, and built iroh, tokio and the
    // rest of the connection for it: half of what each compiled.
    expect(peerDependents(Object.fromEntries(Object.entries(manifests).map(([path, text]) => [named(path), text])))).toEqual([]);
  });

  it('fills acp’s slot and the adapters’ once each, in the engine', () => {
    // acp asks the engine through a function the engine defines (acp/slot.rs), and the harnesses'
    // interface gets the adapters through another (harness/slot.rs). The linker fails a binary
    // that can reach one without a definition, but takes either of two without a word, so this
    // holds each to one definition outside tests, the engine's, and its name to its slot.rs.
    const files = Object.fromEntries(Object.entries(rust).map(([path, text]) => [named(path), text]));
    const only = new Set([...tests].map(named));
    expect([...slotFillings(files, only), ...slotFillings(files, only, ADAPTERS_SLOT)]).toEqual([]);
  });
});

describe('no source file outgrows what one reading can hold', { timeout: 300_000 }, () => {
  // An agent reads a few hundred lines around what it searched for. A file far longer than that
  // is edited without the rule three screens away being seen, and is in every other session's
  // rebase. New code goes in a file of its own; these are the files already over the limit, each
  // at the size it had when its line was written and fifty to a hundred and fifty lines more
  // (the next hundred past fifty), so that a call to something new still fits. Their numbers
  // come down as they're split: a file a hundred and fifty lines under its limit is asked to
  // lower it. The windows' .ts and .tsx outside their tests, and the engine's .rs outside its.
  const lines = (text: string) => text.split('\n').length - (text.endsWith('\n') ? 1 : 0);

  /** What's wrong with the lengths of `files` against `limit` and the list of those past it. */
  function outgrown(files: Record<string, string>, length: (text: string) => number, limit: number, allowed: Record<string, number>, what: string, instead: string): string[] {
    const said: string[] = [];
    const there = new Set<string>();
    for (const [path, text] of Object.entries(files)) {
      const file = named(path);
      there.add(file);
      const [has, may] = [length(text), allowed[file] ?? limit];
      if (has > may) said.push(`${file} is ${has} ${what}, over its ${may}. ${instead}`);
      else if (allowed[file] && has <= may - 150) said.push(`${file} is ${has} ${what} now: lower its limit in src/conventions.test.ts to ${Math.ceil((has + 50) / 100) * 100}${has <= limit ? ' (take its line out)' : ''}.`);
    }
    // A line for a file that's gone would be the next file's of that name to grow into.
    for (const file of Object.keys(allowed)) if (!there.has(file)) said.push(`${file} isn't there any more: take its line out of src/conventions.test.ts.`);
    return said.sort();
  }

  it('in the windows: 1,200 lines', () => {
    const allowed: Record<string, number> = {};
    expect(outgrown(windows, lines, 1200, allowed, 'lines', 'First move a cohesive part of this file that stands by itself into a file of its own (in its own PR), rather than peeling off a tiny file that holds only what you added.')).toEqual([]);
  });

  it('in the engine: 2,000 lines outside a file’s tests', () => {
    const allowed: Record<string, number> = {};
    expect(outgrown(engine, (text) => lines(untested(text)), 2000, allowed, 'lines outside its tests', 'First move a cohesive part of this module that stands by itself into a module of its own (in its own PR; a subsystem is a struct with on_* methods, as ghpoll.rs is), rather than peeling off a tiny file that holds only what you added.')).toEqual([]);
  });
});

describe('no function outgrows what one reading can hold', { timeout: 300_000 }, () => {
  // Cognitive complexity penalizes deeply nested branching and boolean operator switches while
  // letting flat lookup tables (`match`/`switch`) stay cheap. Existing outliers are pinned in
  // `allowed` so they only ratchet down; new functions must stay under the cap without dodging it
  // via sequential helper chains that thread the same mutable state.
  function overComplex(found: Record<string, number>, limit: number, allowed: Record<string, number>, instead: string): string[] {
    const said: string[] = [];
    for (const [id, has] of Object.entries(found)) {
      const may = allowed[id] ?? limit;
      if (has > may) said.push(`${id} has cognitive complexity ${has}, over its ${may}. ${instead}`);
      else if (allowed[id] && has > limit && has <= may - 15) {
        const next = Math.ceil((has + 5) / 10) * 10;
        said.push(`${id} has cognitive complexity ${has} now: lower its limit in src/conventions.test.ts to ${next}.`);
      }
    }
    for (const id of Object.keys(allowed)) {
      if (!(id in found) || found[id] <= limit) said.push(`${id} is gone or at/under ${limit} now: take its line out of src/conventions.test.ts.`);
    }
    return said.sort();
  }

  it('in the windows: cognitive complexity 60', () => {
    const allowed: Record<string, number> = {
      'src/App.tsx::App': 220,
      'src/aheadModel.ts::barMoved': 90,
      'src/aheadModel.ts::sessionAhead': 80,
      'src/aheadModel.ts::settled': 100,
      'src/canvas/cardActs.ts::cardActsOf': 110,
      'src/canvas/workingSet.ts::actionOf': 80,
      'src/canvas/workingSet.ts::buildWorkingSet': 430,
      'src/canvas/workingSetLayout.ts::layoutWorkingSet': 100,
      'src/mainKeys.ts::onMainKey': 290,
      'src/menus.ts::sessionActions': 210,
      'src/menus.ts::sessionsActions': 100,
      'src/quickKeys.ts::onQuickBoxKey': 90,
      'src/route.ts::suggestions': 90,
      'src/turnFolds.ts::foldTurns': 80,
      'src/ui/AccountsSection.tsx::AccountsSection': 170,
      'src/ui/AgentsSection.tsx::AgentsSection': 90,
      'src/ui/Bar.tsx::Bar': 330,
      'src/ui/CanvasView.tsx::CanvasView': 590,
      'src/ui/DesktopPin.tsx::DesktopPin': 130,
      'src/ui/MainBoardList.tsx::MainBoardList': 150,
      'src/ui/MainPanel.tsx::MainPanel': 260,
      'src/ui/Markdown.tsx::blocks': 130,
      'src/ui/Markdown.tsx::inline': 90,
      'src/ui/Meetings.tsx::MeetingsDialog': 130,
      'src/ui/MergeBox.tsx::Loaded': 90,
      'src/ui/Notch.tsx::NotchShell': 160,
      'src/ui/NotchSession.tsx::useNotchStage': 110,
      'src/ui/Peek.tsx::Peek': 230,
      'src/ui/PrBox.tsx::PrBoxView': 130,
      'src/ui/PrBox.tsx::usePrBox': 80,
      'src/ui/PrFiles.tsx::PrFiles': 110,
      'src/ui/PrInspector.tsx::PrDetails': 100,
      'src/ui/Quick.tsx::Quick': 300,
      'src/ui/QuickBar.tsx::QuickBar': 80,
      'src/ui/QuickRows.tsx::QuickRow': 90,
      'src/ui/ScheduleDialog.tsx::ScheduleDialog': 100,
      'src/ui/SchedulesView.tsx::SchedulesView': 100,
      'src/ui/SessionAgent.tsx::SessionAgent': 100,
      'src/ui/SessionApproval.tsx::Approval': 110,
      'src/ui/SessionHeader.tsx::SessionHeader': 130,
      'src/ui/SessionReply.tsx::Composer': 600,
      'src/ui/SessionThread.tsx::SessionThread': 340,
      'src/ui/SessionsView.tsx::SessionsView': 90,
      'src/ui/SetupDialog.tsx::SetupDialog': 110,
      'src/ui/SideStrip.tsx::SideStrip': 90,
      'src/ui/WaitingWork.tsx::WaitingWork': 180,
      'src/ui/WindowFind.tsx::WindowFind': 230,
      'src/ui/WorkingSetCanvas.tsx::WorkingSetCanvas': 530,
      'src/ui/card/CardFace.tsx::CardFace': 100,
      'src/ui/card/CardPopover.tsx::CardDetail': 80,
      'src/ui/settings/RoutingPane.tsx::RoutingPane': 100,
      'src/ui/terminal/shapes.ts::drawShape': 70,
      'src/ui/useQuickActions.ts::useQuickActions': 80,
      'src/ui/useQuickDictation.ts::useQuickDictation': 110,
      'src/ui/useQuickOpen.ts::useQuickOpen': 120,
      'src/ui/useQuickRouting.ts::useQuickRouting': 100,
      'src/ui/useRowDrag.tsx::useRowDrag': 160,
      'src/useArchivedSessions.ts::neededArchivedKeysOf': 100,
      'src/useArchivedSessions.ts::useArchivedSessions': 130,
      'src/useArchivedSessions.ts::useQuickArchived': 70,
      'src/useBoardLists.ts::useBoardLists': 140,
      'src/useMainActions.ts::useMainActions': 90,
      'src/useMainReveal.ts::useMainReveal': 190,
      'src/useTodoView.ts::useTodoView': 190,
      'src/useViewQueues.ts::useViewQueues': 80,
    };
    const found: Record<string, number> = {};
    for (const [file, info] of Object.entries(inWindows())) {
      for (const [fn, score] of Object.entries(info.complexity)) found[`${file}::${fn}`] = score;
    }
    expect(overComplex(found, 60, allowed, 'Simplify the nested branches or extract a cohesive sub-component/pure helper (never mechanical step-splitting).')).toEqual([]);
  });

  it('in the engine: cognitive complexity 50', () => {
    const allowed: Record<string, number> = {
      'src-tauri/crates/engine/src/acp/handover.rs::hand_over_matching': 70,
      'src-tauri/crates/engine/src/acp/handover.rs::restore_unreused_sessions_with': 130,
      'src-tauri/crates/engine/src/acp/handover.rs::take_over_with_grace': 230,
      'src-tauri/crates/engine/src/acp/handover/recovered.rs::take_over_recovered_queues_with': 100,
      'src-tauri/crates/engine/src/acp/remember.rs::queue_write_inner': 70,
      'src-tauri/crates/engine/src/acp/steer.rs::persist_timed_out_rollbacks': 70,
      'src-tauri/crates/engine/src/acp/steer.rs::steer_queued_with': 90,
      'src-tauri/crates/engine/src/acp/steer/prompt.rs::SteerHandoff::on_settled': 190,
      'src-tauri/crates/engine/src/acp/steer/prompt.rs::finish_prompt_steer_after_write': 80,
      'src-tauri/crates/engine/src/acp/steer/prompt.rs::finish_prompt_steer_as': 180,
      'src-tauri/crates/engine/src/acp/steer/prompt.rs::rollback_prompt_steer_locked': 120,
      'src-tauri/crates/engine/src/acp/turn.rs::run_turn_loop': 100,
      'src-tauri/crates/engine/src/agentmove.rs::pick_mcp_account': 70,
      'src-tauri/crates/engine/src/antigravity/records.rs::shell_commands': 200,
      'src-tauri/crates/engine/src/archived.rs::ArchivedIndex::query_for_reader': 110,
      'src-tauri/crates/engine/src/archived.rs::merge_query_pages': 80,
      'src-tauri/crates/engine/src/autoreview/scheduling.rs::Reviewer::due_with': 110,
      'src-tauri/crates/engine/src/autoreview.rs::Reviewer::told': 70,
      'src-tauri/crates/engine/src/autoreview/scheduling.rs::next': 70,
      'src-tauri/crates/engine/src/autosnooze.rs::for_session': 70,
      'src-tauri/crates/engine/src/board.rs::compose_with_occupancy': 80,
      'src-tauri/crates/engine/src/changes.rs::compare': 120,
      'src-tauri/crates/engine/src/chrometabs.rs::Clues::read_in': 60,
      'src-tauri/crates/engine/src/claude/reader.rs::<Reader as crate::harness::Reader>::apply': 70,
      'src-tauri/crates/engine/src/claude/shells.rs::all_from_finished_subagents': 90,
      'src-tauri/crates/engine/src/claude/transcript.rs::apply_tail': 130,
      'src-tauri/crates/engine/src/cli/client.rs::Client::active_archived_sessions': 60,
      'src-tauri/crates/engine/src/cli/listen.rs::listen': 60,
      'src-tauri/crates/engine/src/cli/pr.rs::pr_nudge': 60,
      'src-tauri/crates/engine/src/cli/schedule.rs::schedule': 70,
      'src-tauri/crates/engine/src/cli/schedule.rs::with_options_in': 120,
      'src-tauri/crates/engine/src/cli/start_cmd.rs::start_cmd': 60,
      'src-tauri/crates/engine/src/cli/todo.rs::todo': 90,
      'src-tauri/crates/core/src/config/edit.rs::with_config': 200,
      'src-tauri/crates/core/src/config/render.rs::render': 130,
      'src-tauri/crates/engine/src/engine.rs::Engine::run': 160,
      'src-tauri/crates/engine/src/experiments/report.rs::accumulate_leaderboard': 80,
      'src-tauri/crates/engine/src/experiments/report.rs::apply_op': 70,
      'src-tauri/crates/engine/src/experiments/runner.rs::plan': 280,
      'src-tauri/crates/engine/src/helpers.rs::Reporter::due_with': 120,
      'src-tauri/crates/engine/src/nudges.rs::news_filtered': 60,
      'src-tauri/crates/engine/src/peers.rs::Peers::archived_sessions': 80,
      'src-tauri/crates/engine/src/peers.rs::feed_loop': 70,
      'src-tauri/crates/engine/src/peers.rs::tailnet_loop': 70,
      'src-tauri/crates/engine/src/schedules/runner.rs::plan_in': 160,
      'src-tauri/crates/engine/src/server.rs::idle_loop_with': 130,
      'src-tauri/crates/engine/src/terminal.rs::render': 70,
      'src-tauri/crates/engine/src/todos.rs::TodoStore::apply': 70,
      'src-tauri/crates/engine/src/views.rs::serve_inner': 60,
      'src-tauri/crates/sys/src/rpc.rs::spawn_reader': 80,
      'src-tauri/crates/sys/src/util.rs::simple_commands': 60,
      'src-tauri/crates/terminals/src/lib.rs::run': 340,
      'src-tauri/src/lib.rs::run': 70,
    };
    const found: Record<string, number> = {};
    for (const [file, text] of Object.entries(engineFiles)) {
      for (const [fn, score] of Object.entries(rustCognitive(text))) found[`${file}::${fn}`] = score;
    }
    expect(overComplex(found, 50, allowed, 'Flatten nested states into an explicit enum/transition or cohesive helper instead of layering more guards.')).toEqual([]);
  });
});
