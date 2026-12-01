import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { DatalogViewer } from '../DatalogViewer';

/**
 * The viewer's "Explore" tab: that it exists, switches, and gives the explore
 * view the file path for EVERY format.
 *
 * The path matters: the viewer keeps `logPath` only for `.ltlog`, because the
 * VE replay streams that one format. The explore view analyses whatever file
 * was opened, so for a CSV it must be handed the path some other way, or it
 * would have nothing to analyse.
 */

const CSV = [
  'Time,rpm,map,afr',
  ...Array.from({ length: 5 }, (_, i) => `${i * 0.1},${1000 + i * 100},${30 + i},${14 - i * 0.1}`),
].join('\n');

function analysis(over: Record<string, unknown> = {}) {
  return {
    histograms: [],
    quantiles: [],
    scatters: [],
    totalSamples: 5,
    selectedSamples: 5,
    channels: ['rpm', 'map', 'afr'],
    durationSecs: 0.4,
    ...over,
  };
}

async function openCsv(path = 'C:/logs/drive.csv') {
  (open as unknown as ReturnType<typeof vi.fn>).mockResolvedValue(path);
  const user = userEvent.setup();
  render(<DatalogViewer isConnected={false} />);
  await user.click(screen.getByRole('button', { name: /open log/i }));
  await waitFor(() => expect(screen.getByText(/5 samples/)).toBeTruthy());
}

describe('DatalogViewer — Explore tab', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    (invoke as unknown as ReturnType<typeof vi.fn>).mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
      switch (cmd) {
        case 'read_file_contents':
          return CSV;
        case 'list_tunable_tables':
          return ['veTable1Tbl'];
        case 'analyse_datalog':
          return analysis({ channels: (args?.request as { histograms: string[] })?.histograms ? ['rpm', 'map', 'afr'] : [] });
        default:
          return undefined;
      }
    });
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('offers Explore alongside Analyse and Traces', async () => {
    render(<DatalogViewer isConnected={false} />);
    const tabs = screen.getAllByRole('tab').map((t) => t.textContent?.trim());
    expect(tabs).toEqual(['Analyse', 'Traces', 'Explore']);
  });

  it('switches to Explore and analyses the opened file', async () => {
    await openCsv();
    const user = userEvent.setup();
    await user.click(screen.getByRole('tab', { name: 'Explore' }));
    expect(screen.getByRole('tab', { name: 'Explore' })).toHaveAttribute('aria-selected', 'true');

    // "Update charts", not "Analyse": that is the viewer's own VE-replay
    // button, which is still on screen above this view.
    await user.click(screen.getByRole('button', { name: 'Update charts' }));
    await waitFor(() => {
      const call = vi.mocked(invoke).mock.calls.find((c) => c[0] === 'analyse_datalog');
      expect(call).toBeTruthy();
    });
    const call = vi.mocked(invoke).mock.calls.find((c) => c[0] === 'analyse_datalog')!;
    // The path of the CSV that was opened, which `logPath` would have dropped.
    expect(call[1]).toMatchObject({ path: 'C:/logs/drive.csv' });
  });

  it('says a log is needed when none is open', () => {
    render(<DatalogViewer isConnected={false} />);
    fireEvent.click(screen.getByRole('tab', { name: 'Explore' }));
    expect(screen.getByText(/open a log to explore/i)).toBeTruthy();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('analyse_datalog', expect.anything());
  });
});
