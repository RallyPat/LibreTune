import { act, render, screen, fireEvent } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import LoadAuditDialog, { type LoadIssue } from '../LoadAuditDialog';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const listenMock = vi.mocked(listen);

/** Render the dialog and return a function that fires `project:load_audit`. */
async function renderWithEvent() {
  let handler: ((e: { payload: unknown }) => void) | undefined;
  listenMock.mockImplementation(async (_name, cb) => {
    handler = cb as typeof handler;
    return () => {};
  });
  render(<LoadAuditDialog />);
  await act(async () => {});
  return (payload: unknown) => act(() => handler!({ payload }));
}

// The first issues registered TS lists for a Speeduino 202103 project.
const ISSUES: LoadIssue[] = [
  {
    severity: 'warning',
    message: 'bits constant pinLayout has 132 options for 256 possible values; the rest show as numbers',
    location: { file: 'mainController.ini', line: 256, text: 'pinLayout     = bits,   U08,      15, [0:7]' },
  },
  {
    severity: 'error',
    message: 'could not read constant outputPin0; it is left out',
    location: { file: 'mainController.ini', line: 1184, text: 'outputPin0  = bits      U08,    2,  [0:7],  $comp_IO_Pins' },
  },
];

describe('LoadAuditDialog', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockReset();
  });

  it('asks to review the issues, then lists them errors first with their INI line', async () => {
    const fire = await renderWithEvent();
    fire({ errors: 1, warnings: 1 });

    expect(screen.getByText(/1 errors and 1 warnings during project load/)).toBeInTheDocument();

    invokeMock.mockResolvedValue(ISSUES);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Review' }));
    });

    expect(invokeMock).toHaveBeenCalledWith('get_load_audit');
    const items = screen.getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('could not read constant outputPin0');
    expect(items[0]).toHaveTextContent('[mainController.ini:1184]');
    expect(items[1]).toHaveTextContent('pinLayout has 132 options');
  });

  it('stays closed when the load found nothing', async () => {
    const fire = await renderWithEvent();
    fire({ errors: 0, warnings: 0 });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
