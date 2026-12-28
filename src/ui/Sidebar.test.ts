import { afterEach, describe, expect, it } from 'vitest';
import { setPlatform } from '../platform';
import { analyticsTitle, railLabel } from './Sidebar';

afterEach(() => setPlatform(null));

describe('analyticsTitle', () => {
  it('says the View menu’s key only where there is a View menu', () => {
    setPlatform('mac');
    expect(analyticsTitle()).toBe('Analytics: what sessions used and cost (⇧⌘U)');
    setPlatform('linux');
    expect(analyticsTitle()).toBe('Analytics: what sessions used and cost');
    setPlatform('windows');
    expect(analyticsTitle()).toBe('Analytics: what sessions used and cost');
  });
});

describe('railLabel', () => {
  const queue = { id: 'queue', label: 'Queue', kbd: ['⇧', '⌘', 'I'], badge: 14, badgeTitle: '14 wait on you: sessions, PRs and todos' };
  const sessions = { id: 'sessions', label: 'Sessions', kbd: ['⇧', '⌘', 'S'] };

  it('says what the number on each icon counts', () => {
    setPlatform('mac');
    expect(railLabel(queue, 2)).toBe('Queue (⇧⌘I) · 14 wait on you: sessions, PRs and todos');
    expect(railLabel(sessions, 2)).toBe('Sessions (⇧⌘S) · 2 need you');
    expect(railLabel(sessions, 1)).toBe('Sessions (⇧⌘S) · 1 needs you');
  });

  it('and nothing more where there is none', () => {
    setPlatform('mac');
    expect(railLabel(sessions, 0)).toBe('Sessions (⇧⌘S)');
    expect(railLabel({ ...queue, badge: undefined }, 2)).toBe('Queue (⇧⌘I)');
  });
});
