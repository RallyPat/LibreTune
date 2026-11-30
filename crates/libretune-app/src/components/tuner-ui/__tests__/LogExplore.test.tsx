import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import LogExplore, { type LogAnalysis, type Histogram, type Scatter } from '../LogExplore';

/**
 * The Explore view on its own: what it asks the backend for, and how it shows
 * what comes back.
 *
 * The cases that matter most are the ones that would otherwise fail
 * silently: a filter naming a channel the log lacks (the backend's expression
 * language evaluates an unknown name to 0), and a filter that matches nothing
 * (which must not look like a broken chart).
 */

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

const CHANNELS = ['rpm', 'map', 'afr', 'tps'];

function histogram(over: Partial<Histogram> = {}): Histogram {
  const edges = [1000, 1500, 2000, 2500, 3000];
  return {
    channel: 'rpm',
    min: 1000,
    max: 3000,
    edges,
    counts: [3, 0, 0, 1],
    total: 4,
    sampled: false,
    ...over,
  };
}

function scatter(over: Partial<Scatter> = {}): Scatter {
  return {
    xChannel: 'rpm',
    yChannel: 'map',
    points: [1000, 30, 3000, 80],
    xRange: { min: 1000, max: 3000 },
    yRange: { min: 30, max: 80 },
    sampleCount: 2,
    ...over,
  };
}

function analysis(over: Partial<LogAnalysis> = {}): LogAnalysis {
  return {
    histograms: [histogram()],
    quantiles: [
      {
        channel: 'rpm', count: 4, estimated: false, mean: 1500,
        p05: 1000, p25: 1000, p50: 1000, p75: 1000, p95: 3000,
      },
    ],
    scatters: [scatter()],
    totalSamples: 4,
    selectedSamples: 4,
    channels: CHANNELS,
    durationSecs: 12.5,
    ...over,
  };
}

function lastRequest(): { path: string; request: Record<string, unknown> } {
  const call = [...invokeMock.mock.calls].reverse().find((c) => c[0] === 'analyse_datalog');
  if (!call) throw new Error('analyse_datalog was never invoked');
  return call[1] as { path: string; request: Record<string, unknown> };
}

/** The run button, whatever its current label ("Update charts" / "Working…"). */
function runButton(): HTMLElement {
  const btn = screen
    .getAllByRole('button')
    .find((b) => /update charts|working/i.test(b.textContent ?? ''));
  if (!btn) throw new Error('run button not rendered');
  return btn;
}

async function update() {
  fireEvent.click(runButton());
  // Let the mocked invoke resolve and the state update render.
  await act(async () => { await Promise.resolve(); });
}

describe('LogExplore', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(analysis());
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('asks for the chosen histogram, scatter pair, bins and filter, against the file', async () => {
    render(<LogExplore logPath="C:/logs/drive.ltlog" channels={CHANNELS} />);
    // Defaults: first channel for the histogram, first two for the scatter.
    await update();
    expect(lastRequest()).toEqual({
      path: 'C:/logs/drive.ltlog',
      request: { histograms: ['rpm'], scatters: [['rpm', 'map']], bins: 40, filter: null },
    });
  });

  it('sends the typed filter and omits it when blank', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    const box = screen.getByRole('textbox', { name: 'Sample filter' });
    fireEvent.change(box, { target: { value: '  rpm > 2000 && tps > 30  ' } });
    await update();
    expect(lastRequest().request.filter).toBe('rpm > 2000 && tps > 30');
    fireEvent.change(box, { target: { value: '   ' } });
    await update();
    expect(lastRequest().request.filter).toBeNull();
  });

  it('does not ask for a scatter whose X and Y are the same channel', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={['rpm']} />);
    await update();
    expect(lastRequest().request.scatters).toEqual([]);
    expect(screen.getByText(/different channel for X and Y/i)).toBeTruthy();
  });

  it('shows the backend filter error verbatim, so the unknown channel is named', async () => {
    invokeMock.mockRejectedValue(
      "the filter uses 'afr1', which is not a channel in this log",
    );
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain("'afr1'");
    // No stale numbers from a previous run are left on screen.
    expect(screen.queryByRole('img', { name: /Distribution of/ })).toBeNull();
  });

  it('says so when the filter matched no samples, instead of showing empty charts', async () => {
    invokeMock.mockResolvedValue(analysis({ histograms: [], quantiles: [], scatters: [], selectedSamples: 0 }));
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toMatch(/none of the 4 samples/i);
  });

  it('reports how many samples a filter kept', async () => {
    invokeMock.mockResolvedValue(analysis({ totalSamples: 8000, selectedSamples: 1234 }));
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    const status = screen.getByRole('status');
    expect(status.textContent).toContain('1,234');
    expect(status.textContent).toContain('8,000');
  });

  it('says "All N samples" when nothing was filtered out', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    expect(screen.getByRole('status').textContent).toMatch(/All 4 samples/);
  });

  it('flags estimated figures on a long log', async () => {
    invokeMock.mockResolvedValue(analysis({ histograms: [histogram({ sampled: true })] }));
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    expect(screen.getByText(/these figures are estimates/i)).toBeTruthy();
  });

  it('does not claim estimates on a short log', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    expect(screen.queryByText(/these figures are estimates/i)).toBeNull();
  });

  it('draws one bar per bin from the histogram edges', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    await update();
    const svg = screen.getByRole('img', { name: /Distribution of rpm/ });
    expect(svg.querySelectorAll('rect.le-bar')).toHaveLength(4);
  });

  it('ignores a response that arrives after a newer request', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    let resolveFirst!: (v: LogAnalysis) => void;
    let n = 0;
    invokeMock.mockImplementation(() => {
      n += 1;
      return n === 1
        ? new Promise<LogAnalysis>((r) => { resolveFirst = r; })
        : Promise.resolve(analysis({ totalSamples: 999 }));
    });

    fireEvent.click(runButton());
    await act(async () => { await Promise.resolve(); });
    await update(); // second request answers at once
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('999'));

    // The first (slow) response lands last, carrying different numbers.
    await act(async () => { resolveFirst(analysis({ totalSamples: 111 })); });
    expect(screen.getByRole('status').textContent).toContain('999');
    expect(screen.getByRole('status').textContent).not.toContain('111');
  });

  it('clears the previous result when the log changes', async () => {
    const { rerender } = render(<LogExplore logPath="C:/logs/a.csv" channels={CHANNELS} />);
    await update();
    expect(screen.getByRole('img', { name: /Distribution of rpm/ })).toBeTruthy();

    rerender(<LogExplore logPath="C:/logs/b.csv" channels={CHANNELS} />);
    // Numbers from log A must not stay on screen for log B.
    expect(screen.queryByRole('img', { name: /Distribution of rpm/ })).toBeNull();
  });

  it('repicks channels that the new log does not have', () => {
    const { rerender } = render(<LogExplore logPath="C:/logs/a.csv" channels={['rpm', 'map']} />);
    expect((screen.getByRole('combobox', { name: 'Histogram channel' }) as HTMLSelectElement).value).toBe('rpm');

    rerender(<LogExplore logPath="C:/logs/b.csv" channels={['tps', 'clt']} />);
    expect((screen.getByRole('combobox', { name: 'Histogram channel' }) as HTMLSelectElement).value).toBe('tps');
    expect((screen.getByRole('combobox', { name: 'Scatter X channel' }) as HTMLSelectElement).value).toBe('tps');
    expect((screen.getByRole('combobox', { name: 'Scatter Y channel' }) as HTMLSelectElement).value).toBe('clt');
  });

  it('runs from the filter box with Enter', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    invokeMock.mockClear();
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Sample filter' }), { key: 'Enter' });
    await act(async () => { await Promise.resolve(); });
    expect(invokeMock.mock.calls.some((c) => c[0] === 'analyse_datalog')).toBe(true);
  });

  it('clamps the bin count to what the backend accepts', async () => {
    render(<LogExplore logPath="C:/logs/d.csv" channels={CHANNELS} />);
    const bins = screen.getByRole('spinbutton', { name: 'Histogram bins' });
    fireEvent.change(bins, { target: { value: '99999' } });
    await update();
    expect(lastRequest().request.bins).toBe(200);
    fireEvent.change(bins, { target: { value: '-5' } });
    await update();
    expect(lastRequest().request.bins).toBe(1);
  });
});
