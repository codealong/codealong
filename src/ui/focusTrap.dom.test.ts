// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { focusAtEnd } from './focusTrap';

afterEach(() => {
  document.body.innerHTML = '';
});

describe('focusAtEnd', () => {
  it('focuses the matched field with the caret at its end when no dialog is up', () => {
    const composer = document.createElement('textarea');
    composer.className = 'target';
    composer.value = 'hello world';
    document.body.appendChild(composer);
    composer.setSelectionRange(0, 0);

    focusAtEnd('.target');

    expect(document.activeElement).toBe(composer);
    expect(composer.selectionStart).toBe(composer.value.length);
    expect(composer.selectionEnd).toBe(composer.value.length);
  });

  it('does not steal focus out of a modal dialog', () => {
    const composer = document.createElement('textarea');
    composer.className = 'target';
    composer.value = 'behind';
    document.body.appendChild(composer);

    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    const dialogBox = document.createElement('textarea');
    dialogBox.value = 'inside dialog';
    dialog.appendChild(dialogBox);
    document.body.appendChild(dialog);
    dialogBox.focus();
    dialogBox.setSelectionRange(dialogBox.value.length, dialogBox.value.length);

    focusAtEnd('.target');

    expect(document.activeElement).toBe(dialogBox);
    expect(dialogBox.selectionStart).toBe(dialogBox.value.length);
  });
});
