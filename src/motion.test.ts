import { describe, expect, it } from 'vitest';
import { msOf } from './motion';

describe('msOf', () => {
  it('reads a time as it’s written, and as the build shortens it', () => {
    expect(['180ms', '.18s', ' 180ms', '2s', '0s'].map(msOf)).toEqual([180, 180, 180, 2000, 0]);
    expect(['', '180', 'fast', '180px'].map(msOf)).toEqual([null, null, null, null]);
  });
});
