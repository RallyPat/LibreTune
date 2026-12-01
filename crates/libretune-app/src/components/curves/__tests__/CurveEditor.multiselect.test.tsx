import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import CurveEditor, { type CurveData } from '../CurveEditor';

/**
 * Multi-selection on 1D curves: click / shift / ctrl semantics, Ctrl+A, and
 * the batch operations applied to every selected point.
 *
 * The assertions that matter are the ones on what gets PERSISTED — the
 * `update_curve_data` payload — because that is what reaches the tune.
 */
const invokeMock = vi.fn().mockResolvedValue(undefined);
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

function curveData(overrides: Partial<CurveData> = {}): CurveData {
  return {
    name: 'testCurve',
    title: 'Test Curve',
    x_bins: [0, 10, 20, 30, 40],
    y_bins: [10, 30, 70, 30, 10],
    x_label: 'RPM',
    y_label: 'Duty %',
    ...overrides,
  };
}

type Row = HTMLElement;

function rows(): Row[] {
  return screen.getAllByRole('row');
}

/** Data rows only (drops the header row). */
function dataRows(): Row[] {
  return rows().slice(1);
}

function isRowSelected(row: Row): boolean {
  return row.className.includes('selected');
}

function selectedCount(): number {
  return dataRows().filter(isRowSelected).length;
}

function clickRow(index: number, opts: { shift?: boolean; ctrl?: boolean } = {}) {
  fireEvent.click(rows()[index + 1], {
    shiftKey: !!opts.shift,
    ctrlKey: !!opts.ctrl,
    metaKey: !!opts.ctrl,
  });
}

/** Last `update_curve_data` payload, as the Y values it was given. */
function lastPersistedY(): number[] {
  const call = [...invokeMock.mock.calls].reverse().find((c) => c[0] === 'update_curve_data');
  if (!call) throw new Error('update_curve_data was never invoked');
  return (call[1] as { yValues: number[] }).yValues;
}

function editor(): Element {
  const el = document.querySelector('.curve-editor');
  if (!el) throw new Error('curve editor not rendered');
  return el;
}

describe('CurveEditor multi-selection', () => {
  beforeEach(() => {
    invokeMock.mockClear();
    vi.spyOn(window, 'prompt').mockReturnValue(null);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('plain click selects one row; ctrl-click adds to the selection', () => {
    render(<CurveEditor data={curveData()} />);
    clickRow(1);
    expect(selectedCount()).toBe(1);
    expect(isRowSelected(dataRows()[1])).toBe(true);

    clickRow(3, { ctrl: true });
    expect(selectedCount()).toBe(2);
    expect(isRowSelected(dataRows()[1])).toBe(true);
    expect(isRowSelected(dataRows()[3])).toBe(true);
  });

  it('ctrl-click on a selected row unselects it', () => {
    render(<CurveEditor data={curveData()} />);
    clickRow(1);
    clickRow(1, { ctrl: true });
    expect(selectedCount()).toBe(0);
  });

  it('shift-click selects the range from the anchor', () => {
    render(<CurveEditor data={curveData()} />);
    clickRow(1);
    clickRow(3, { shift: true });
    expect(selectedCount()).toBe(3);
    expect(dataRows().map(isRowSelected)).toEqual([false, true, true, true, false]);
  });

  it('Ctrl+A selects every row; Escape clears', () => {
    render(<CurveEditor data={curveData()} />);
    fireEvent.keyDown(editor(), { key: 'a', ctrlKey: true });
    expect(selectedCount()).toBe(5);
    fireEvent.keyDown(editor(), { key: 'Escape' });
    expect(selectedCount()).toBe(0);
  });

  it('interpolate fills the selected interior from the endpoints', () => {
    render(<CurveEditor data={curveData()} />);
    clickRow(1);
    clickRow(3, { shift: true }); // values 30, 70, 30 -> endpoints 30 and 30
    fireEvent.keyDown(editor(), { key: '/' });
    // Middle point becomes the midpoint of 30 and 30; others untouched.
    const y = lastPersistedY();
    expect(y[0]).toBeCloseTo(10);
    expect(y[1]).toBeCloseTo(30);
    expect(y[2]).toBeCloseTo(30);
    expect(y[3]).toBeCloseTo(30);
    expect(y[4]).toBeCloseTo(10);
  });

  it('smooth applies a 1-2-1 average and holds the selection endpoints', () => {
    render(<CurveEditor data={curveData()} />);
    clickRow(0);
    clickRow(4, { shift: true }); // all: 10, 30, 70, 30, 10
    fireEvent.keyDown(editor(), { key: 's' });
    const y = lastPersistedY();
    expect(y[0]).toBeCloseTo(10); // endpoints held
    expect(y[4]).toBeCloseTo(10);
    expect(y[1]).toBeCloseTo((10 + 2 * 30 + 70) / 4);
    expect(y[2]).toBeCloseTo((30 + 2 * 70 + 30) / 4);
    expect(y[3]).toBeCloseTo((70 + 2 * 30 + 10) / 4);
  });

  it('set-equal writes the entered value to exactly the selected rows', () => {
    vi.spyOn(window, 'prompt').mockReturnValue('42');
    render(<CurveEditor data={curveData()} />);
    clickRow(1);
    clickRow(3, { shift: true });
    fireEvent.keyDown(editor(), { key: '=' });
    expect(lastPersistedY().map((v) => Math.round(v))).toEqual([10, 42, 42, 42, 10]);
  });

  it('batch keys do nothing with no selection', () => {
    render(<CurveEditor data={curveData()} />);
    invokeMock.mockClear();
    fireEvent.keyDown(editor(), { key: '/' });
    fireEvent.keyDown(editor(), { key: 's' });
    fireEvent.keyDown(editor(), { key: '>' });
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('does not treat modified keys as batch operations', () => {
    render(<CurveEditor data={curveData()} />);
    fireEvent.keyDown(editor(), { key: 'a', ctrlKey: true });
    invokeMock.mockClear();
    // 's' with Ctrl is Save, not Smooth. It must not touch the curve.
    fireEvent.keyDown(editor(), { key: 's', ctrlKey: true });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
