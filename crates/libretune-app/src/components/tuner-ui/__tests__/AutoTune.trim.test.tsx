/**
 * Per-cylinder fuel trims in the AutoTune picker. A trim is tuned on its own,
 * from its own cylinder's sensor, so it is a different mode from a VE table:
 * the picker must say so, must never default to one, and must never offer one
 * as the secondary (which `start_autotune` refuses).
 */
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { vi, describe, it, expect, beforeEach } from 'vitest';

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { ToastProvider } from '../../../contexts/ToastContext';
import { AutoTune } from '../AutoTune';
import { useRealtimeStore } from '../../../stores/realtimeStore';

const invokeMock = invoke as unknown as ReturnType<typeof vi.fn>;

const TABLE_DATA = {
  title: 'table',
  x_bins: [1000, 2000],
  y_bins: [20, 80],
  z_values: [
    [50, 60],
    [70, 80],
  ],
  x_output_channel: 'rpm',
  y_output_channel: 'map',
};

// The hazard: the trims sort ahead of the fuel table and their names begin
// with "fuel". On an INI whose main fuel table is named `ve*` the /^ve/i
// pattern still wins, but one whose fuel table is named otherwise (here
// `fuelTable`) would have AutoTune open on a per-cylinder trim.
const FUEL_TABLES = [
  { name: 'fuelTrimTable1Tbl', title: 'Fuel Trim 1' },
  { name: 'fuelTrimTable2Tbl', title: 'Fuel Trim 2' },
  { name: 'fuelTable', title: 'Fuel Table' },
];
const TRIMS = ['fuelTrimTable1Tbl', 'fuelTrimTable2Tbl'];

function mockInvoke() {
  invokeMock.mockReset();
  invokeMock.mockImplementation((cmd: string, args: any) => {
    if (cmd === 'get_ve_analyze_config') return Promise.resolve(null);
    if (cmd === 'get_tables') return Promise.resolve(FUEL_TABLES);
    if (cmd === 'list_tunable_tables') return Promise.resolve(FUEL_TABLES.map((t) => t.name));
    if (cmd === 'list_trim_tables') return Promise.resolve(TRIMS);
    if (cmd === 'get_table_data')
      return Promise.resolve({ ...TABLE_DATA, name: args?.tableName });
    if (cmd === 'get_available_channels') return Promise.resolve([]);
    if (cmd === 'get_settings') return Promise.resolve({});
    if (cmd === 'get_autotune_status')
      return Promise.resolve({
        running: false,
        tableName: null,
        secondaryTableName: null,
        acceptedSamples: 0,
        rejections: [],
        resolvedLoadSource: null,
      });
    if (cmd === 'get_autotune_recommendations') return Promise.resolve([]);
    return Promise.resolve();
  });
}

const selectNextTo = async (text: string | RegExp) => {
  const label = await screen.findByText(text);
  const select = label.parentElement?.querySelector('select');
  if (!select) throw new Error(`select not found next to ${text}`);
  return select as HTMLSelectElement;
};

const optionLabels = (select: HTMLSelectElement) =>
  Array.from(select.options).map((o) => o.textContent ?? '');

describe('AutoTune picker with per-cylinder fuel trims', () => {
  beforeEach(() => {
    localStorage.clear();
    useRealtimeStore.getState().clearChannels();
    mockInvoke();
  });

  it('labels trims as trims and does not default to one', async () => {
    // No `tableName` prop: the picker chooses, as it does from the Tools menu.
    render(
      <ToastProvider>
        <AutoTune isConnected />
      </ToastProvider>,
    );

    const primary = await selectNextTo('Primary:');
    await waitFor(() => expect(primary.options.length).toBe(3));
    expect(optionLabels(primary)).toEqual([
      'Fuel Trim 1 — per-cylinder trim',
      'Fuel Trim 2 — per-cylinder trim',
      'Fuel Table',
    ]);
    // Both trims match /fuel/i and sort first; the fuel table must still win.
    await waitFor(() => expect(primary.value).toBe('fuelTable'));
  });

  it('never offers a trim as the secondary table', async () => {
    render(
      <ToastProvider>
        <AutoTune tableName="fuelTable" isConnected />
      </ToastProvider>,
    );

    const primary = await selectNextTo('Primary:');
    await waitFor(() => expect(primary.options.length).toBe(3));

    const label = await screen.findByText(/Secondary:/i);
    const checkbox = label.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await userEvent.click(checkbox);

    const secondary = await selectNextTo(/Secondary:/i);
    await waitFor(() => expect(secondary.disabled).toBe(false));
    expect(secondary.value).toBe('');
    // Both other tables are trims, so there is nothing valid to pair with.
    expect(optionLabels(secondary)).toEqual(['No other fuel tables']);
  });
});
