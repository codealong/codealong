import { describe, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { AppStartChoice } from './startInApp';
import { startSaid, type StartExtras } from './QuickStart';
import type { UnderBotOption } from './useQuickBots';

// What's said of a start in the quick panel: on Start's tooltip, and on the line under the box,
// which is for what can't wait for a tooltip. Northwind's app starts on its main checkout.
const app = fx.lane({ id: '/r/northwind/app', path: '/r/northwind/app', project: 'Northwind', repo: 'app', callsign: 'app', origin: 'main' });
const plan: Parameters<typeof startSaid>[0] = { lane: app, account: 'northwind', place: 'terminal', mac: null, reading: false, newWorktree: false, onModel: ' on Opus', prompted: true, terminal: 'Ghostty', behind: false };
const extras: StartExtras = { codexProjects: [], app: null, title: 'Start in app (main)', under: null, incognito: false, named: null, prompt: true, notes: [], also: false };
const said = (over: Partial<typeof plan> = {}, more: Partial<StartExtras> = {}) => startSaid({ ...plan, ...over }, { ...extras, ...more });
const under = (standalone: boolean): UnderBotOption => ({ bot: { name: 'Coordinator' } as UnderBotOption['bot'], device: null, standalone, onToggle: () => {} });

describe('what’s said of a start', () => {
  it('is all on the tooltip for most starts, with nothing under the box', () => {
    expect(said()).toEqual({ ready: true, tip: 'Start in app (main) · Northwind · app\nStarts northwind on Opus in app in Ghostty.', note: '' });
  });

  it('says why it can’t start under the box, but not while what it would start from is still being read', () => {
    expect(said({ place: null, unavailable: 'Install the command line first.' })).toMatchObject({ ready: false, note: 'Install the command line first.' });
    expect(said({ lane: null })).toMatchObject({ ready: false, note: 'No worktrees in this project yet.' });
    expect(said({ lane: null, reading: true })).toMatchObject({ ready: false, note: '' });
  });

  it('says who may be on it already under the box, leaving out what there’s nothing to say of', () => {
    expect(said({}, { notes: ['“Kestrel” may already be doing this.', '', null, false, 'Runs /deploy. '] }).note).toBe('“Kestrel” may already be doing this. Runs /deploy.');
  });

  it('says whom it reports back to on the tooltip, and nobody when it starts on its own', () => {
    expect(said({}, { under: under(false) }).tip).toContain('Reports back to Coordinator. Starts northwind');
    expect(said({}, { under: under(true) }).tip).not.toContain('Reports back');
  });

  it('says an incognito prompt goes to nobody else, and a start with nothing typed only that it’s apart', () => {
    expect(said({}, { incognito: true }).note).toBe('Kept apart from your other sessions, so there’s no one else to send it to.');
    expect(said({}, { incognito: true, prompt: false }).note).toBe('Kept apart from your other sessions.');
    // Named with an @, a bot gets it in its own session.
    expect(said({}, { incognito: true, prompt: false, named: 'Coordinator' }).note).toBe('Sent to Coordinator, this isn’t incognito.');
    expect(said({}, { named: 'Coordinator' }).note).toBe('');
  });

  it('is the app’s own to say when one is picked to take the prompt', () => {
    const atlas = (why: string | null): AppStartChoice => ({ name: 'Atlas Desktop', selected: true, title: '', why, pick: () => {}, launch: () => Promise.resolve() });
    expect(said({}, { app: atlas(null), also: 'Attachments go as file paths.' })).toEqual({ ready: true, tip: 'Start in app (main) · Northwind · app\nStarts northwind on Opus in Atlas Desktop.', note: '' });
    expect(said({}, { app: atlas('Write a first prompt.') })).toMatchObject({ ready: false, note: 'Write a first prompt.' });
    expect(said({}, { app: { ...atlas('Write a first prompt.'), selected: false } }).ready).toBe(true);
  });
});
