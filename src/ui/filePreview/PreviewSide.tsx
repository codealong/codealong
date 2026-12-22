// The list beside the file preview: all a session presented, together as it presented them, under
// what it said of them and when; a folder opens in place to what's in it.

import { useEffect, useRef } from 'react';
import type { FilesFrom } from '../../api';
import { holdsCount, iconOf, namedId, sizeWords, spotId, type FileRow } from '../../filePreview';
import { absolute } from '../../format';
import type { FileBundle } from '../../types';
import { cx, Icon } from '../primitives';
import { MidCut, Thumb } from './FileBits';

/** When it presented them: the time today, the day before that. */
function whenWords(at: number): string {
  if (!at) return '';
  const day = new Date(at);
  return day.toDateString() === new Date().toDateString() ? day.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' }) : day.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

interface PreviewSideProps {
  from: FilesFrom;
  rows: { bundle: FileBundle; rows: FileRow[] }[];
  /** The file shown (`spotId`). */
  shown: string;
  open: ReadonlySet<string>;
  /** The folders macOS protects that you've said to show (`namedId`). */
  said: ReadonlySet<string>;
  onShow: (row: FileRow) => void;
  onToggle: (row: FileRow) => void;
}

export function PreviewSide({ from, rows, shown, open, said, onShow, onToggle }: PreviewSideProps) {
  const list = useRef<HTMLElement>(null);
  useEffect(() => {
    list.current?.querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [shown]);
  return (
    <nav ref={list} className="ca-fileview-side" aria-label="Files this session showed you">
      {rows.map(({ bundle, rows: files }) => (
        <section key={`${bundle.cursor}:${bundle.n}`} className="ca-fileview-bundle">
          <h3 className="ca-fileview-group">
            <span title={bundle.caption}>{bundle.caption ?? (files.length === 1 ? 'A file' : 'Files')}</span>
            <span title={bundle.at ? absolute(bundle.at) : undefined}>{whenWords(bundle.at)}</span>
          </h3>
          {files.map((r) => (
            <SideRow key={spotId(r.at)} from={from} row={r} on={spotId(r.at) === shown} open={open.has(spotId(r.at))} asked={said.has(namedId(r.at))} onShow={() => onShow(r)} onToggle={() => onToggle(r)} />
          ))}
        </section>
      ))}
    </nav>
  );
}

function SideRow({ from, row, on, open, asked, onShow, onToggle }: { from: FilesFrom; row: FileRow; on: boolean; open: boolean; asked: boolean; onShow: () => void; onToggle: () => void }) {
  const { at, entry, depth } = row;
  const folder = entry.kind === 'folder';
  const size = entry.kind === 'gone' ? '' : folder ? entry.holds && holdsCount(entry.holds) : sizeWords(entry.size);
  return (
    <div className={cx('ca-fileview-row', on && 'is-on', entry.kind === 'gone' && 'is-gone')} data-depth={Math.min(depth, 4)}>
      {folder && (
        <button type="button" className="ca-fileview-twist" aria-expanded={open} aria-label={open ? `Close ${entry.name}` : `Open ${entry.name}`} onClick={onToggle}>
          <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
        </button>
      )}
      <button type="button" className="ca-fileview-pick" aria-current={on || undefined} title={entry.shown} onClick={onShow}>
        {folder ? <Icon name={entry.protected && !asked ? 'lock' : iconOf(entry)} size={14} /> : <Thumb from={from} at={at} entry={entry} asked={asked} className="ca-fileview-lead" />}
        <MidCut name={folder ? `${entry.name}/` : entry.name} />
        <span className="ca-fileview-size">{size}</span>
      </button>
    </div>
  );
}
