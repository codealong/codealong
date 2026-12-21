// A session owned by a configured `[apps.session_target]` app: its chip on rows and in the detail
// header (`HostAppChip`), and the footer that replaces the reply composer (`HostAppFoot`) so
// Codealong never resumes or forks the session outside the app that owns it.

import type { ReactNode } from 'react';
import type { SessionHostApp } from '../types';
import { Button, Chip, Icon } from './primitives';

/** Where a session owned by `[apps.session_target]` runs, on its row and in its detail header:
 *  the app icon and the target's configured name. In the detail header, clicking opens the
 *  conversation in that app when the app supports opening it; on a row, double-clicking the row
 *  or its account chip opens it so the row stays free of duplicate open targets. */
export function HostAppChip({ app, onOpen }: { app: SessionHostApp | undefined; onOpen?: () => void }) {
  if (!app) return null;
  const canOpen = app.openable && !!onOpen;
  return (
    <Chip
      className="ca-hostappchip"
      title={`Runs in ${app.name}: this session is owned by ${app.name} and doesn’t resume in a terminal`}
      does={canOpen ? `open in ${app.name}` : undefined}
      act={canOpen ? onOpen : undefined}
    >
      <Icon name="app" size={12} />
      <span className="ca-hostappchip-name">{app.name}</span>
    </Chip>
  );
}

/** Stands in the reply box's place for a session owned by a configured `[apps.session_target]`
 *  app: says where it runs instead of offering to resume it in a terminal, and offers Open in
 *  `<app>` when the app can open the conversation (omitted when an Approval bar above already
 *  offers Answer in `<app>`). */
export function HostAppFoot({ app, remote, waiting, onOpen, above }: { app: SessionHostApp; remote: boolean; waiting: boolean; onOpen: () => void; above?: ReactNode }) {
  const showOpen = app.openable && !remote && !waiting;
  return (
    <>
      {!waiting && above}
      <div className="ca-hostapp-foot">
        <div className="ca-hostapp-foot-note">
          <Icon name="app" size={14} />
          <span>
            Runs in <span className="ca-hostapp-foot-name">{app.name}</span>. Reply in the app.
          </span>
        </div>
        {showOpen && (
          <Button size="sm" variant="secondary" icon="arrow-up-right" onClick={onOpen}>
            Open in {app.name}
          </Button>
        )}
      </div>
    </>
  );
}
