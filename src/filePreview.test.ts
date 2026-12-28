import { describe, expect, it } from 'vitest';
import { comingWords, crumbsOf, fileView, filterEntries, filterTree, holdsWords, iconOf, inside, listedAt, listedRows, namedId, nextOf, parentOf, picturesFrom, presentedWords, shutWords, sizeWords, spotId, typeWord } from './filePreview';
import type { FileBundle, FileEntry, FolderList, FolderTree } from './types';

const file = (path: string, more: Partial<FileEntry> = {}): FileEntry => ({ path, shown: path, name: path.slice(path.lastIndexOf('/') + 1), kind: 'file', size: 10, changed: 1, ...more });
const bundle = (cursor: number, files: FileEntry[]): FileBundle => ({ cursor, n: 0, at: cursor, files });

describe('what a file is', () => {
  it('goes by its name for how it shows and what it’s called', () => {
    const said = ['a.PNG', 'tour.mp4', 'plan.md', 'tour.html', 'rooms.json', 'LICENSE', 'sculpture.glb', 'brief.pdf'].map((n) => [fileView(n), typeWord(n), iconOf({ name: n, kind: 'file' })]);
    expect(said).toEqual([
      ['image', 'PNG', 'photo'],
      ['video', 'MP4', 'movie'],
      ['markdown', 'Markdown', 'file-text'],
      ['html', 'HTML', 'world'],
      ['text', 'JSON', 'code'],
      ['text', 'File', 'file-text'],
      ['binary', '3D model (glTF binary)', 'box'],
      ['pdf', 'PDF', 'file-text'],
    ]);
    // A file can be named anything, what every object has included.
    expect(fileView('x.constructor')).toBe('text');
  });

  it('says sizes as the Finder does, and how far along one is', () => {
    expect([0, 1, 812, 2100, 214_000, 999_600, 1_800_000, 26_400_000, 512_000_000, 3_100_000_000].map(sizeWords)).toEqual(['0 bytes', '1 byte', '812 bytes', '2.1 KB', '214 KB', '1.0 MB', '1.8 MB', '26.4 MB', '512 MB', '3.1 GB']);
    expect(comingWords(1_100_000, 2_600_000)).toBe('1.1 of 2.6 MB');
    expect(comingWords(0, 214_000)).toBe('0 of 214 KB');
  });

  it('counts what a session named, not what its folders hold, and each once', () => {
    const renders = file('/w/renders', { kind: 'folder', holds: { images: 900, others: 40, bytes: 1 } });
    expect(presentedWords([bundle(1, [file('/w/a.png'), renders]), bundle(2, [file('/w/a.png'), file('/w/b.md')])])).toBe('2 files, 1 folder');
    expect(presentedWords([bundle(1, [renders, file('/w/logo', { kind: 'folder' })])])).toBe('2 folders');
    expect(presentedWords([bundle(1, [file('/w/a.png')])])).toBe('1 file');
    expect(presentedWords([])).toBeNull();
    expect(holdsWords({ images: 6, others: 1, bytes: 0 })).toBe('6 images, 1 file');
    expect(holdsWords({ images: 0, others: 2, bytes: 0, more: true })).toBe('2 files and more');
    expect(holdsWords({ images: 0, others: 0, bytes: 0 })).toBe('Empty');
  });

  it('shortens a long folder in its middle', () => {
    expect(parentOf('~/projects/northwind-app/README.md')).toBe('~/projects/northwind-app');
    expect(parentOf('~/projects/northwind-app/.claude/worktrees/tidy/renders/a.png')).toBe('~/projects/northwind-app/…/tidy/renders');
    expect(parentOf('/tmp/tour.html')).toBe('/tmp');
  });
});

describe('a folder’s filter', () => {
  const entries = [file('/w/README.md'), file('/w/package-lock.json'), file('/w/package.json'), file('/w/docs', { kind: 'folder', holds: { images: 0, others: 1, bytes: 1, names: ['package.md'] } })];
  const left = (text: string) => filterEntries(entries, text).map((h) => h.entry.name);

  it('leaves the names that hold every word, less those that hold one after a dash', () => {
    expect(left('  ')).toEqual(['README.md', 'package-lock.json', 'package.json', 'docs']);
    expect(left('JSON pack')).toEqual(['package-lock.json', 'package.json']);
    expect(left('json -lock')).toEqual(['package.json']);
    expect(left('nothing')).toEqual([]);
  });

  it('goes by a folder’s own name, its slash too, and says where the words fall', () => {
    expect(left('docs/')).toEqual(['docs']);
    expect(left('/')).toEqual(['docs']);
    expect(filterEntries(entries, 'json lock')).toEqual([{ dir: '', entry: entries[1], marks: [[8, 12], [13, 17]] }]);
  });

  const tree: FolderTree = {
    folders: [
      { way: '', files: [{ name: 'README.md', size: 1 }, { name: 'package-lock.json', size: 1 }, { name: 'package.json', size: 1 }] },
      { way: 'docs', files: [{ name: 'guide.md', size: 7 }, { name: 'package.md', size: 8 }] },
      { way: 'node_modules', files: [], shut: true },
      { way: 'docs/art', files: [{ name: 'guide.png', size: 9 }] },
      { way: 'docs/node_modules', files: [], shut: true },
    ],
  };
  const list: FolderList = { folder: file('/w', { kind: 'folder' }), entries };
  const under = (text: string) => filterTree(list, tree, text).map((h) => `${h.dir}${h.entry.name}`);

  it('goes through the folders in it by the whole way to each, but for what’s only in a folder that matches', () => {
    expect(under('guide')).toEqual(['docs/guide.md', 'docs/art/guide.png']);
    expect(under('png docs')).toEqual(['docs/art/guide.png']);
    expect(under('art/gui')).toEqual(['docs/art/guide.png']);
    // The folder itself is one of its own, and all in it isn't what was asked for.
    expect(under('docs')).toEqual([]);
    expect(under('art')).toEqual(['docs/art']);
    expect(under('guide -art')).toEqual(['docs/guide.md']);
    expect(under('package')).toEqual(['docs/package.md']);
    // Words that only leave things out don't bring up everything else.
    expect(under('-guide')).toEqual([]);
  });

  it('says where one further in is, and marks the way to it with its name', () => {
    expect(filterTree(list, tree, 'art png')).toEqual([{ dir: 'docs/art/', entry: file('/w/docs/art/guide.png', { size: 9, changed: 0 }), marks: [[5, 8], [15, 18]] }]);
    expect(shutWords(tree)).toBe('node_modules/');
    expect(shutWords({ folders: [] })).toBeNull();
  });

  it('has the rest of a folder that lists only its first', () => {
    const some = { ...list, entries: entries.slice(0, 1), more: true };
    expect(filterTree(some, tree, 'package').map((h) => [h.dir, h.entry.name])).toEqual([['', 'package-lock.json'], ['', 'package.json'], ['docs/', 'package.md']]);
  });
});

describe('the way from one file to the next', () => {
  const renders = { cursor: 1, n: 0, path: '/w/renders' };
  const bundles = [bundle(1, [file('/w/a.png'), file('/w/renders', { kind: 'folder' }), file('/w/b.md')]), bundle(2, [file('/w/c.png')])];
  const list = (path: string, entries: FileEntry[]): FolderList => ({ folder: file(path, { kind: 'folder' }), entries });
  const lists = new Map([
    [spotId(renders), list('/w/renders', [file('/w/renders/cameras.json'), file('/w/renders/1.png'), file('/w/renders/2.png'), file('/w/renders/light', { kind: 'folder' })])],
    [spotId(inside(renders, 'light')), list('/w/renders/light', [file('/w/renders/light/3.png')])],
  ]);
  const names = (rows: { entry: FileEntry }[]) => rows.map((r) => r.entry.name);

  it('turns through every picture presented, those right in a folder in its place', () => {
    const pictures = picturesFrom({ cursor: 1, n: 0, path: '/w/a.png' }, bundles, lists);
    expect(names(pictures)).toEqual(['a.png', '1.png', '2.png', 'c.png']);
    expect(nextOf(pictures, inside(renders, '2.png'), 1, true)?.entry.name).toBe('c.png');
    expect(nextOf(pictures, { cursor: 2, n: 0, path: '/w/c.png' }, 1, true)?.entry.name).toBe('a.png');
    // One deeper in, or in a folder that was only written about, goes round its own folder.
    expect(names(picturesFrom(inside(inside(renders, 'light'), '3.png'), bundles, lists))).toEqual(['3.png']);
    expect(picturesFrom({ cursor: 9, n: 0, path: '/w/elsewhere.png' }, bundles, lists)).toEqual([]);
  });

  it('goes down the list as it stands, into the folders that are open', () => {
    const rows = (open: string[]) => listedRows(bundles, lists, new Set(open)).flatMap((b) => b.rows);
    expect(names(rows([]))).toEqual(['a.png', 'renders', 'b.md', 'c.png']);
    const open = rows([spotId(renders)]);
    expect(open.map((r) => [r.entry.name, r.depth])).toEqual([['a.png', 0], ['renders', 0], ['cameras.json', 1], ['1.png', 1], ['2.png', 1], ['light', 1], ['b.md', 0], ['c.png', 0]]);
    expect(nextOf(open, renders, 1)?.entry.name).toBe('cameras.json');
    expect(nextOf(open, { cursor: 2, n: 0, path: '/w/c.png' }, 1)).toBeNull();
    expect(nextOf(open, { cursor: 9, n: 0, path: '/w/elsewhere' }, 1)).toBeNull();
  });

  it('finds a file it presented in the list, however it was named', () => {
    const said = { cursor: 7, n: 2, path: 'b.md' };
    expect(listedAt(bundles, said, file('/w/b.md')).at).toEqual({ cursor: 1, n: 0, path: '/w/b.md' });
    expect(listedAt(bundles, { cursor: 7, n: 2, path: '/w/c.png' }).at.cursor).toBe(2);
    expect(listedAt(bundles, said)).toEqual({ at: said, entry: undefined });
    const twice = [...bundles, bundle(3, [file('/w/a.png')])];
    expect(listedAt(twice, { cursor: 1, n: 0, path: '/w/a.png' }).at.cursor).toBe(1);
    expect(listedAt(twice, said, file('/w/a.png')).at.cursor).toBe(3);
  });

  it('says the way to a file from the folder its session named, and no further up', () => {
    const at = inside(inside(renders, 'light'), '3.png');
    expect(at.entry).toBe('light/3.png');
    expect(crumbsOf(at).map((c) => [c.name, c.at.entry ?? ''])).toEqual([['renders', ''], ['light', 'light']]);
    expect(crumbsOf(renders)).toEqual([]);
    // Saying to show the folder is saying it of all that's in it.
    expect(namedId(at)).toBe(namedId(renders));
    expect(crumbsOf({ cursor: 1, n: 0, path: '/w/README.md', asset: 'renders/', entry: '1.png' }).map((c) => c.name)).toEqual(['renders']);
  });
});
