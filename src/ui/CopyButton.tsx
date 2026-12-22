// Copying from a session's conversation: a button that copies some text and says so for a
// moment, and a code block that shows one when you hover it, with Run beside it for shell
// commands (RunButton.tsx).

import { useContext, useEffect, useState, type ReactNode } from 'react';
import { Button, cx, Icon } from './primitives';
import { isCommandBlock, RunButton, RunContext, useShellCommands, type RunPlace } from './RunButton';

/** With a `label` it's one of a window's own actions, drawn as they are (a labeled button),
 *  and says how it went where its label was; without one it's the small button a code block or
 *  a message has, which says so beside its icon. */
export function CopyButton({ text, title = 'Copy', className, label, icon = 'copy', disabled }: { text: string; title?: string; className?: string; label?: string; icon?: string; disabled?: boolean }) {
  const [copied, setCopied] = useState<'yes' | 'no' | null>(null);
  useEffect(() => {
    if (!copied) return;
    const id = window.setTimeout(() => setCopied(null), 1500);
    return () => window.clearTimeout(id);
  }, [copied]);
  const copy = (e: { stopPropagation: () => void }) => {
    e.stopPropagation();
    navigator.clipboard.writeText(text).then(
      () => setCopied('yes'),
      () => setCopied('no'),
    );
  };
  if (label !== undefined) {
    return (
      <Button variant="ghost" size="sm" icon={copied === 'yes' ? 'check' : icon} title={title} aria-label={label} disabled={disabled} className={className} onClick={copy}>
        {copied === 'yes' ? 'Copied' : copied === 'no' ? 'Couldn’t copy' : label}
      </Button>
    );
  }
  return (
    <button
      type="button"
      className={cx('ca-copybtn', copied === 'yes' && 'is-copied', className)}
      title={copied === 'yes' ? 'Copied' : copied === 'no' ? 'Couldn’t copy' : title}
      aria-label={title}
      disabled={disabled}
      onClick={copy}
    >
      <Icon name={copied === 'yes' ? 'check' : 'copy'} size={13} stroke={copied === 'yes' ? 2.25 : 1.75} />
      {copied && <span>{copied === 'yes' ? 'Copied' : 'Couldn’t copy'}</span>}
    </button>
  );
}

/** Preformatted text you can select, with a Copy button on hover. `run` marks shell commands,
 *  which get a Run button too in a session on this Mac: they run in a tab of yours, where
 *  `run.folder` says they ran or else where the session works, and the session is told what they
 *  printed (`RunPlace.run`). `run.session` marks a command led by `!` for the session's shell,
 *  which runs as `!` in the session's box does, as typed; any other block runs without its
 *  comments, a `!` in it being the shell's. `run.ifCommands` marks a block that doesn't say it's
 *  shell, which gets Run only when each of its lines starts with a command (`isCommandBlock`).
 *  `children` is the text as it's drawn, when that's more than the text: a tool's output with
 *  its links. */
export function CodeBlock({ text, className, run, children }: { text: string; className?: string; run?: { folder?: string; session?: boolean; ifCommands?: boolean }; children?: ReactNode }) {
  const place = useContext(RunContext);
  const commands = useShellCommands(!!run?.ifCommands && !!place);
  const runs = !!run && (!run.ifCommands || (!!commands && isCommandBlock(text, commands)));
  const target: RunPlace | null = !runs || !place
    ? null
    : run.folder
      ? run.folder !== place.folder
        ? { ...place, folder: run.folder, freshFolder: run.folder, reusing: false, forceFresh: true }
        : { ...place, freshFolder: run.folder }
      : place;
  const [failed, setFailed] = useState<string | null>(null);
  return (
    <div className="ca-codeblock">
      <pre className={className}>{children ?? text}</pre>
      <div className="ca-codeblock-tools">
        {target && <RunButton text={text} block={!run?.session} place={target} onFailed={setFailed} />}
        <CopyButton text={text} title="Copy" />
      </div>
      {failed && (
        <p className="ca-codeblock-note" role="alert">
          {failed}
        </p>
      )}
    </div>
  );
}
