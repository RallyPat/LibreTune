import { describe, expect, it } from 'vitest';
import { pickTraces, traceLabel, type LoggerField } from '../TriggerScopeView';

/**
 * Which fields of a csv-kind logger become traces.
 *
 * The field lists below are copied from real INIs in the reference corpus,
 * because "csv" covers two very different loggers and the rule has to hold
 * for both:
 *
 *   rusEFI/FOME `triggerScope` — two voltage channels.
 *   MS2Extra `mapLogger`       — packed bit-fields where several fields are
 *                                flags, and some read the SAME bits two ways.
 */

const f = (
  name: string,
  label: string,
  startBit: number,
  bitCount: number,
  units: string,
): LoggerField => ({ name, label, startBit, bitCount, units });

/** rusEFI_FOME_master…proteus_f4: `loggerDef = triggerScope, …, csv` */
const RUSEFI_TRIGGER_SCOPE: LoggerField[] = [
  f('channel1', 'Channel 1', 0, 8, 'v'),
  f('channel2', 'Channel 2', 8, 8, 'v'),
];

/** MS2Extracomms340v2: `loggerDef = mapLogger, "MAP Logger", csv` */
const MS2_MAP_LOGGER: LoggerField[] = [
  f('nonMap', 'Not MAP', 15, 1, 'Flag'),
  f('mapWindow', 'MAPwindow', 14, 1, 'Flag'),
  f('rpmPrint', 'isRPM', 14, 1, 'Flag'),
  f('mapSensor', 'Sensor', 10, 3, '#'),
  f('mapAdc', 'MAP ADC', 0, 10, 'ADC'),
  f('sampleRpm', 'RPM', 0, 14, 'rpm'),
  f('toothno', 'Tooth No', 0, 13, 'tooth'),
];

describe('TriggerScopeView pickTraces', () => {
  it('plots both voltage channels of the rusEFI trigger scope', () => {
    expect(pickTraces(RUSEFI_TRIGGER_SCOPE).map((x) => x.name)).toEqual(['channel1', 'channel2']);
  });

  it('never plots a Flag field: a status bit is not a signal', () => {
    const names = pickTraces(MS2_MAP_LOGGER).map((x) => x.name);
    expect(names).not.toContain('nonMap');
    expect(names).not.toContain('mapWindow');
    expect(names).not.toContain('rpmPrint');
  });

  it('plots only one of several fields that decode the same bits', () => {
    // In the MAP logger the record is read three ways, selected by flag
    // bits: mapAdc (bits 0-9), sampleRpm (bits 0-13) and toothno (bits
    // 0-12) all start at bit 0. They are alternative decodings of one
    // sample, not three simultaneous signals, so only the first-declared
    // is plotted and the others must never appear.
    const names = pickTraces(MS2_MAP_LOGGER).map((x) => x.name);
    expect(names.filter((n) => ['mapAdc', 'sampleRpm', 'toothno'].includes(n))).toEqual(['mapAdc']);
    expect(names).not.toContain('toothno');
    expect(names).not.toContain('sampleRpm');
  });

  it('plots the non-overlapping MAP-logger fields and nothing else', () => {
    // mapSensor (bits 10-12) sits in a gap of mapAdc (bits 0-9), so both
    // are real and both are kept; the flags are dropped.
    expect(pickTraces(MS2_MAP_LOGGER).map((x) => x.name)).toEqual(['mapSensor', 'mapAdc']);
  });

  it('a flag on top of a value field does not block that field', () => {
    // mapWindow / rpmPrint share bit 14 with no value field here, but the
    // rule must be order-independent: a Flag never claims bits, so a value
    // field declared AFTER a flag on the same bits is still plotted.
    const fields = [f('flag', 'F', 0, 1, 'Flag'), f('val', 'V', 0, 8, 'v')];
    expect(pickTraces(fields).map((x) => x.name)).toEqual(['val']);
  });

  it('keeps genuinely separate fields and drops only the overlapping one', () => {
    const fields = [
      f('a', 'A', 0, 8, 'v'),
      f('b', 'B', 8, 8, 'v'),   // adjacent, no overlap
      f('c', 'C', 4, 8, 'v'),   // overlaps both a and b
      f('d', 'D', 16, 8, 'v'),  // separate
    ];
    expect(pickTraces(fields).map((x) => x.name)).toEqual(['a', 'b', 'd']);
  });

  it('caps the number of traces and keeps INI order', () => {
    const many = Array.from({ length: 7 }, (_, i) => f(`c${i}`, `Ch ${i}`, i * 8, 8, 'v'));
    expect(pickTraces(many).map((x) => x.name)).toEqual(['c0', 'c1', 'c2', 'c3']);
  });

  it('is case-insensitive about the Flag unit and tolerates padding', () => {
    const fields = [f('a', 'A', 0, 1, ' flag '), f('b', 'B', 1, 8, 'V')];
    expect(pickTraces(fields).map((x) => x.name)).toEqual(['b']);
  });

  it('returns nothing for a logger with no plottable fields', () => {
    expect(pickTraces([f('x', 'X', 0, 1, 'Flag')])).toEqual([]);
    expect(pickTraces([])).toEqual([]);
  });
});

describe('TriggerScopeView traceLabel', () => {
  it('appends the unit the INI declares, so volts are not mistaken for counts', () => {
    expect(traceLabel(f('channel1', 'Channel 1', 0, 8, 'v'))).toBe('Channel 1 (v)');
    expect(traceLabel(f('mapAdc', 'MAP ADC', 0, 10, 'ADC'))).toBe('MAP ADC (ADC)');
  });

  it('omits the parentheses when the INI gives no unit', () => {
    expect(traceLabel(f('x', 'X', 0, 8, ''))).toBe('X');
  });
});
