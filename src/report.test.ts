// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { GITHUB_DIDNT_ANSWER, githubDidntAnswer } from './report';

describe('GitHub not answering', () => {
  it('is told by the engine’s own words for it', () => {
    const github = readFileSync(fileURLToPath(new URL('../src-tauri/crates/github/src/lib.rs', import.meta.url)), 'utf8');
    expect(github).toContain(`pub const DIDNT_ANSWER: &str = "${GITHUB_DIDNT_ANSWER}";`);
    expect(githubDidntAnswer(GITHUB_DIDNT_ANSWER)).toBe(true);
    // GitHub saying no is said where it happened.
    expect(githubDidntAnswer('GitHub: gh HTTP 404: Not Found')).toBe(false);
    expect(githubDidntAnswer("Couldn't approve #12: GitHub didn't answer.")).toBe(false);
    expect(githubDidntAnswer(undefined)).toBe(false);
  });
});
