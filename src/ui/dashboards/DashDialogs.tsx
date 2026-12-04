// The Dashboards view's dialogs: a dashboard's name, for a new one or a new name, and the question
// before taking away a dashboard or a section, which can't be undone.

import { useEffect, useRef, useState } from 'react';
import { Button, Dialog } from '../primitives';

export function NameDialog({ title, lede, name: was, done, onSave, onClose }: { title: string; lede: string; name: string; done: string; onSave: (name: string) => void; onClose: () => void }) {
  const [name, setName] = useState(was);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.select(), []);
  const next = name.trim();
  return (
    <Dialog
      className="ca-renamedlg"
      title={title}
      lede={lede}
      onClose={onClose}
      onSubmit={() => {
        if (next && next !== was) onSave(next);
        onClose();
      }}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={!next}>
            {done}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <label className="ca-field">
          <span>Name</span>
          <input ref={input} value={name} autoFocus spellCheck={false} maxLength={100} onChange={(e) => setName(e.target.value)} />
        </label>
      </div>
    </Dialog>
  );
}

export function ConfirmDialog({ title, lede, done, onDo, onClose }: { title: string; lede: string; done: string; onDo: () => void; onClose: () => void }) {
  return (
    <Dialog
      className="ca-renamedlg"
      title={title}
      lede={lede}
      onClose={onClose}
      onSubmit={() => {
        onDo();
        onClose();
      }}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" autoFocus>
            {done}
          </Button>
        </>
      }
    />
  );
}
