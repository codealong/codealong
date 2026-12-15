// Shared click and right-click actions for any local file named in a conversation (Markdown.tsx
// `PathCode`, `FileLink`, `FileHref`, LocalImage.tsx, SentFiles.tsx, SessionThread.tsx).

import { createContext, useContext, useState, type MouseEvent } from 'react';
import { copyImage, editFile, openFile, revealFile, terminalFile, yourEditor, yourTerminal } from '../api';
import { showContextMenu } from '../contextMenu';
import type { PathAt } from '../filePaths';
import { fileMenu } from '../menus';
import { platform } from '../platform';
import { errorText, WindowReport } from '../report';
import { openTerminal } from '../terminals';
import type { PathKind } from '../types';

/** The local session key whose drawer receives Codealong terminals opened from paths inside it
 *  (SessionPanel.tsx). Null outside a session with a drawer, which opens a standalone Codealong
 *  terminal window instead. */
export const FileTerminalSession = createContext<string | null>(null);

/** What a file a conversation names does: a click opens it, in your editor at its line where the
 *  path gave one, else in the app that opens its kind (launch.rs `open_file`, which shows in the
 *  Finder what opening would run); a right-click offers each way, terminals in Codealong and your
 *  terminal app, an optional in-app `preview` when given, and its path (menus.ts `fileMenu`), and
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
  const open = () => tried(line != null && kind === 'file' ? editFile(path, line) : openFile(path));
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
  return { why, open, menu: (e: MouseEvent) => show(e, false), pictureMenu: (e: MouseEvent) => show(e, true) };
}

/** Why a file didn't open, beside it, in a window that gave no other way to say it. */
export function FileWhy({ why }: { why: string | null }) {
  return why ? (
    <span className="ca-md-file-why" role="status">
      {why}
    </span>
  ) : null;
}
