// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import { BotPanel } from './BotFace';

if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

const BOT: BotItem = {
  id: 'b-kes',
  slug: 'kestrel',
  name: 'Kestrel',
  prompt: 'Keep the release notes.',
  folder: '',
  account: '',
  freshAfter: '1d',
  quiet: true,
  paused: false,
  may: { send: true, start: true, wake: false },
  createdAt: 0,
  updatedAt: 0,
  n: 0,
  waiting: 0,
  triggers: [],
  past: [],
  runs: [],
  notes: '',
};

const SHOT = 'images/0123456789abcdef.png';

/** A paste of `files`, with `text` beside them, as WebKit hands one to a box. */
function paste(el: Element, files: File[], text = '') {
  const e = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(e, 'clipboardData', { value: { files, items: [], getData: (t: string) => (t === 'text/plain' ? text : '') } });
  el.dispatchEvent(e);
  return e;
}

function write(el: HTMLTextAreaElement, text: string) {
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(el, text);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

describe('the box of a bot with no session', () => {
  it('takes a pasted screenshot, shows it over the words and sends it with them', async () => {
    engine.answer('save_attachment', { kind: 'image', path: SHOT, name: 'shot.png' });
    const lane = fx.lane({ id: '/r/app', project: 'Northwind' });
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);
    act(() =>
      root.render(
        <BotPanel bot={BOT} session={fx.session({ title: 'Kestrel', bot: { id: BOT.id, slug: BOT.slug, name: BOT.name, n: 0, current: false } })} lane={lane} now={fx.NOW} usage={[]} lanes={[lane]} onEdit={() => {}} report={{ error: (m) => { throw new Error(m); }, info: () => {} }} />,
      ),
    );
    const box = el.querySelector<HTMLTextAreaElement>('.ca-botbox-text')!;
    const sendButton = () => el.querySelector<HTMLButtonElement>('.ca-botbox .ca-composer-send')!;
    expect(sendButton().disabled).toBe(true);

    let pasted!: Event;
    act(() => void (pasted = paste(box, [new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47])], 'shot.png', { type: 'image/png' })])));
    expect(pasted.defaultPrevented).toBe(true);
    await settle();
    await settle();
    expect(engine.sent('save_attachment')).toHaveLength(1);
    expect(el.querySelector(`.ca-botbox .ca-imgthumb img`)).not.toBeNull();
    // A screenshot alone is something to send.
    expect(sendButton().disabled).toBe(false);

    act(() => write(box, 'The footer overlaps here'));
    act(() => sendButton().click());
    await settle();
    const sends = engine.sent('bot_op').map((a) => a.op as { op: string; id: string; text: string }).filter((o) => o.op === 'send');
    expect(sends).toEqual([{ op: 'send', id: BOT.id, text: `The footer overlaps here\n\n![image](${SHOT})` }]);
    // Sent, the box is empty again, its strip too.
    expect(box.value).toBe('');
    expect(el.querySelector('.ca-botbox .ca-imgthumb')).toBeNull();

    // A copy from an app that puts a picture beside its text pastes the text, as every box does.
    let copied!: Event;
    act(() => void (copied = paste(box, [new File([new Uint8Array([1])], 'cell.png', { type: 'image/png' })], 'Q3 total')));
    expect(copied.defaultPrevented).toBe(false);
    expect(engine.sent('save_attachment')).toHaveLength(1);

    act(() => root.unmount());
    el.remove();
  });
});
