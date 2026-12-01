import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import MathChannelsDialog from '../MathChannelsDialog';

/**
 * Math Channels dialog: expression checking and live preview.
 *
 * `check_math_expression` / `preview_math_expression` are mocked so the
 * tests are about what the dialog DOES with a response, not about the parser.
 */

type Check = { syntaxOk: boolean; message: string; unknownVariables: string[] };

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

const VALID: Check = { syntaxOk: true, message: 'Valid expression', unknownVariables: [] };

/** Answers for commands no test overrides: no channels, one INI channel `map`. */
function defaultAnswer(cmd: string): unknown {
  switch (cmd) {
    case 'get_math_channels':
      return [];
    case 'get_available_channels':
      return [{ name: 'map' }];
    default:
      return undefined;
  }
}

/** Build a handler that overrides some commands and falls back to the defaults. */
function withOverrides(overrides: Record<string, () => unknown>) {
  return async (cmd: string) => (cmd in overrides ? overrides[cmd]() : defaultAnswer(cmd));
}

function checkCalls(): string[] {
  return invokeMock.mock.calls.filter((c) => c[0] === 'check_math_expression').map((c) => c[1].expr);
}

/** Open the "new channel" form and type an expression. */
async function openNewAndType(text: string) {
  render(<MathChannelsDialog onClose={() => {}} />);
  fireEvent.click(screen.getByRole('button', { name: /create new channel/i }));
  const input = screen.getByPlaceholderText('(map - 100) * 0.145');
  typeInto(input, text);
  return input;
}

/**
 * Change the expression the way a real keystroke does: value AND caret.
 * jsdom leaves selectionStart at 0 when only `value` is set, whereas a
 * browser moves the caret to the end as the user types. Autocomplete reads
 * the text before the caret, so without the caret it sees an empty string.
 */
function typeInto(input: HTMLElement, text: string) {
  fireEvent.change(input, { target: { value: text, selectionStart: text.length, selectionEnd: text.length } });
}

/** Resolve a deferred `check_math_expression` manually. */
function deferredCheck() {
  let resolve!: (v: Check) => void;
  const promise = new Promise<Check>((r) => { resolve = r; });
  return { promise, resolve };
}

async function flushDebounce() {
  // CHECK_DEBOUNCE_MS is 400ms; real timers keep the test honest about it.
  await act(async () => { await new Promise((r) => setTimeout(r, 500)); });
}

describe('MathChannelsDialog', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (cmd: string) => defaultAnswer(cmd));
    vi.spyOn(window, 'alert').mockImplementation(() => {});
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows a syntax error as invalid and disables Save', async () => {
    invokeMock.mockImplementation(
      withOverrides({
        check_math_expression: () => ({ syntaxOk: false, message: 'unexpected end of expression', unknownVariables: [] }),
      }),
    );
    await openNewAndType('map +');
    await flushDebounce();

    expect(await screen.findByText('unexpected end of expression')).toBeTruthy();
    expect(screen.getByRole('button', { name: /save channel/i })).toHaveProperty('disabled', true);
    expect(screen.queryByText(/unknown channel/i)).toBeNull();
  });

  it('warns about unknown variables but still allows saving', async () => {
    invokeMock.mockImplementation(
      withOverrides({
        check_math_expression: () => ({ syntaxOk: true, message: 'Valid expression', unknownVariables: ['mpa'] }),
        preview_math_expression: () => ({ value: null, inputs: [['mpa', null]], note: 'Connection or definition missing' }),
      }),
    );
    await openNewAndType('mpa * 2');
    await flushDebounce();

    // The sentence spans a wrapper and an inner <span>, so match the wrapper
    // by role + class and assert on its full text.
    await waitFor(() => {
      const warning = screen
        .getAllByRole('status')
        .find((el) => el.className.includes('warning'));
      expect(warning?.textContent).toBe('Unknown channel: mpa — will read 0 at runtime');
    });
    expect(screen.getByRole('button', { name: /save channel/i })).toHaveProperty('disabled', false);
  });

  it('ignores a stale check response that arrives after newer text', async () => {
    const first = deferredCheck();
    let call = 0;
    invokeMock.mockImplementation(
      withOverrides({
        // The first request hangs; later ones answer immediately.
        check_math_expression: () => (call++ === 0 ? first.promise : { ...VALID, message: 'second verdict' }),
      }),
    );

    const input = await openNewAndType('map');
    await flushDebounce(); // first check is now in flight, unresolved
    typeInto(input, 'map * 2');
    await flushDebounce();

    expect(await screen.findByText('second verdict')).toBeTruthy();

    // Now the stale response for the OLD text finally lands.
    await act(async () => { first.resolve({ ...VALID, message: 'STALE VERDICT' }); });
    await act(async () => { await Promise.resolve(); });

    expect(screen.queryByText('STALE VERDICT')).toBeNull();
    expect(screen.getByText('second verdict')).toBeTruthy();
  });

  it('displays the live preview value with its units', async () => {
    invokeMock.mockImplementation(
      withOverrides({
        check_math_expression: () => VALID,
        preview_math_expression: () => ({ value: 7.25, inputs: [['map', 150]], note: null }),
      }),
    );
    const input = await openNewAndType('(map - 100) * 0.145');
    fireEvent.change(screen.getByPlaceholderText('psi'), { target: { value: 'psi' } });
    await flushDebounce();

    await waitFor(() => expect(screen.getByText('= 7.25 psi')).toBeTruthy());
    expect(screen.getByText(/map=150/)).toBeTruthy();
    expect(input.getAttribute('aria-expanded')).toBe('false');
  });

  it('offers matching channel names and accepts one with Tab', async () => {
    invokeMock.mockImplementation(
      withOverrides({
        check_math_expression: () => VALID,
        get_available_channels: () => [{ name: 'map' }, { name: 'mapSensor' }],
      }),
    );
    const input = (await openNewAndType('ma')) as HTMLInputElement;
    const list = await screen.findByRole('listbox', { name: /channel suggestions/i });
    expect(list.textContent).toContain('mapSensor');
    expect(input.getAttribute('aria-expanded')).toBe('true');

    fireEvent.keyDown(input, { key: 'ArrowDown' });
    fireEvent.keyDown(input, { key: 'Tab' });

    expect(screen.queryByRole('listbox')).toBeNull();
    expect(input.value).toBe('mapSensor');
  });

  it('does not offer suggestions for a complete channel name', async () => {
    await openNewAndType('map');
    await flushDebounce();
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  it('keeps the suggestion list open after typing settles', async () => {
    // The list must survive the debounced validation effect (400ms), which
    // re-renders the form several times after the keystroke. A polling
    // `findBy` would accept a list that only flashes for one render, so
    // wait for those effects to finish and then require it to still be there.
    const input = (await openNewAndType('ma')) as HTMLInputElement;
    await flushDebounce(); // let the validation effect and its timer run
    const list = screen.queryByRole('listbox', { name: /channel suggestions/i });
    expect(list).toBeTruthy();
    // The default channel list declares only `map`.
    expect(list!.textContent).toContain('map');
    expect(input.getAttribute('aria-expanded')).toBe('true');
  });

  it('still offers suggestions when typing beat the channel list loading', async () => {
    // Hold the channel list back until the user has already typed, so the
    // first keystroke computes against an empty list.
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'get_available_channels') {
        await gate;
        return [{ name: 'map' }, { name: 'mapSensor' }];
      }
      return withOverrides({ check_math_expression: () => VALID })(cmd);
    });

    render(<MathChannelsDialog onClose={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: /create new channel/i }));
    const input = screen.getByPlaceholderText('(map - 100) * 0.145') as HTMLInputElement;
    input.focus();
    typeInto(input, 'ma');
    expect(screen.queryByRole('listbox')).toBeNull(); // nothing known yet

    await act(async () => { release(); });

    // The list arriving late must fill in the suggestions by itself.
    expect(await screen.findByRole('listbox', { name: /channel suggestions/i })).toBeTruthy();
    expect(input.getAttribute('aria-expanded')).toBe('true');
  });

  it('saves the trimmed channel through set_math_channel', async () => {
    invokeMock.mockImplementation(withOverrides({ check_math_expression: () => VALID }));
    await openNewAndType('  map * 2  ');
    await flushDebounce();

    fireEvent.click(await screen.findByRole('button', { name: /save channel/i }));

    await waitFor(() => {
      const call = invokeMock.mock.calls.find((c) => c[0] === 'set_math_channel');
      expect(call).toBeTruthy();
    });
    const saved = invokeMock.mock.calls.find((c) => c[0] === 'set_math_channel')![1].channel;
    expect(saved).toEqual({ name: 'NewChannel', units: '', expression: 'map * 2' });
  });

  it('checks the expression only after typing settles', async () => {
    const input = await openNewAndType('m');
    typeInto(input, 'ma');
    typeInto(input, 'map');
    expect(checkCalls()).toEqual([]); // nothing sent mid-burst
    await flushDebounce();
    expect(checkCalls()).toEqual(['map']); // one request, for the final text
  });
});
