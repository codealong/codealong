import { expect, test } from 'vitest';

test('fails on purpose, on a branch that never lands', () => expect(1).toBe(2));
