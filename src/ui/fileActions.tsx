// Shared click and right-click actions for any file named in a conversation (Markdown.tsx
// `PathCode`, `FileLink`, `FileHref`, LocalImage.tsx, SentFiles.tsx, ThreadRows.tsx): a click opens
// it in the file preview (filePreview/), and its menu offers each other way: a file here in your
// editor, its app, the Finder or a terminal, and one on another machine a copy of it here.

import { createContext, useContext, useState, type MouseEvent, type ReactNode } from 'react';
import { copyImage, editFile, openFile, revealFile, saveCopies, terminalFile, yourEditor, yourTerminal } from '../api';
import { showContextMenu } from '../contextMenu';
import type { PathAt } from '../filePaths';
import { bringFile } from '../fileLooks';
import { awayFileMenu, fileMenu } from '../menus';
import { platform } from '../platform';
import { errorText, WindowReport } from '../report';
import { openTerminal } from '../terminals';
import type { PathKind } from '../types';
import { useFilesFrom, useOpenFile, type NamedFile, type PreviewAsk } from './filePreview/filesHere';

/** The local session key whose drawer receives Codealong terminals opened from paths inside it
 *  (SessionPanel.tsx). Null outside a session with a drawer, which opens a standalone Codealong
 *  terminal window instead. */
export const FileTerminalSession = createContext<string | null>(null);

/** The menu of a file here: the `preview` a click opens, the app that opens its kind (launch.rs
 *  `open_file`, which shows in the Finder what opening would run), your editor, at its line where
 *  the path gave one, terminals in Codealong and your terminal app, and its path (menus.ts `fileMenu`), and
 *  on a picture shown in place (`pictureMenu`) Copy image too. What goes wrong (a file in a
 *  scratch folder is often gone by the time you look) is said as the window says it, a toast in
 *  the main window (report.ts `WindowReport`), and beside the file (`why`) where no window gave
 *  a way: said in place in the main window, it ran into the agent's own sentence around the name. */
export function useFileActions({ path, line }: PathAt, kind: PathKind, preview?: () => void) {
  const [why, setWhy] = useState<string | null>(null);
  const sessionKey = useContext(FileTerminalSession);
  const windowReport = useContext(WindowReport);
  const failed = (message: string) => (windowReport ? windowReport.error(message) : setWhy(message));
  const tried = (work: Promise<unknown>) => {
    setWhy(null);
    work.catch((err: unknown) => failed(errorText(err)));
  };
  const show = (e: MouseEvent, picture: boolean) => {
    e.preventDefault();
    e.stopPropagation();
    // A copied path needs no word; one that couldn't be copied says so with the rest.
    const report = { error: failed, info: () => {} };
    tried(
      Promise.all([yourEditor(), yourTerminal()]).then(([editor, term]) =>
        showContextMenu(
          fileMenu(path, kind, {
            report,
            editor,
            preview,
            open: () => tried(openFile(path)),
            edit: () => tried(editFile(path, line)),
            reveal: () => tried(revealFile(path)),
            ownTerminal: platform() !== 'windows' ? () => tried(openTerminal(sessionKey ?? '', path)) : undefined,
            terminal: term.id !== 'codealong' ? { name: term.name, run: () => tried(terminalFile(path)) } : undefined,
            copyImage: picture ? () => tried(copyImage(path)) : undefined,
          }),
        ),
      ),
    );
  };
  return { why, menu: (e: MouseEvent) => show(e, false), pictureMenu: (e: MouseEvent) => show(e, true), tried, failed };
}

/** What a file a conversation names does, wherever it is (`useNamedFile`): a click opens it in the
 *  preview, at its line where the path gave one, with what else is known of it (`more`); its menu is
 *  its machine's (`useFileActions`, or for one on another machine, a copy to open or save). None of
 *  it for null, which names nothing. `dialog` is the preview, where no session's panel has one. */
export function useNamedFileActions(file: NamedFile | null, line: number | null, more?: Partial<PreviewAsk>): { why: string | null; open: () => void; menu: (e: MouseEvent) => void; pictureMenu: (e: MouseEvent) => void; dialog: ReactNode } {
  const preview = useOpenFile();
  const from = useFilesFrom();
  const open = () => {
    if (file) preview.open({ at: file.at, entry: file.entry, line, ...more });
  };
  const here = useFileActions({ path: file?.path ?? '', line }, file?.kind ?? 'file', open);
  if (!file?.away) return { why: here.why, open, menu: here.menu, pictureMenu: here.pictureMenu, dialog: preview.dialog };
  const menu = (e: MouseEvent, picture: boolean) => {
    e.preventDefault();
    e.stopPropagation();
    const copy = () => bringFile(from?.from.key ?? '', file.at, false);
    // One macOS protects there is shown first, where the question it brings up is explained.
    const reads = file.kind === 'file' && !file.entry?.protected;
    here.tried(
      showContextMenu(
        awayFileMenu(file.path, {
          report: { error: here.failed, info: () => {} },
          preview: open,
          open: reads ? () => here.tried(copy().then(openFile)) : undefined,
          save: reads ? () => here.tried(copy().then((path) => saveCopies([path]))) : undefined,
          copyImage: reads && picture ? () => here.tried(copy().then(copyImage)) : undefined,
        }),
      ),
    );
  };
  return { why: here.why, open, menu: (e) => menu(e, false), pictureMenu: (e) => menu(e, true), dialog: preview.dialog };
}

/** Why a file didn't open, beside it, in a window that gave no other way to say it. */
export function FileWhy({ why }: { why: string | null }) {
  return why ? (
    <span className="ca-md-file-why" role="status">
      {why}
    </span>
  ) : null;
}
