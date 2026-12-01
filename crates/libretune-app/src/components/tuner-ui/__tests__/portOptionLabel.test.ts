import { describe, expect, it } from 'vitest';
import { portOptionLabel, type PortDetail } from '../dialogs/ConnectionDialog';

/**
 * Text shown for each port in the connection picker.
 *
 * The option's VALUE is always the bare port name (see the component tests in
 * ConnectionDialog.test.tsx); this is only about what the user reads.
 */
describe('portOptionLabel', () => {
  const usb: PortDetail = { kind: 'usb', product: 'USB Serial Port', manufacturer: 'Silicon Labs' };

  it('labels a port the OS reports as Bluetooth', () => {
    expect(portOptionLabel('COM7', { kind: 'bluetooth' })).toBe('COM7 — Bluetooth');
  });

  it('shows the product name for a USB adapter', () => {
    expect(portOptionLabel('COM3', usb)).toBe('COM3 — USB Serial Port');
  });

  it('shows only the bare name when nothing useful is known', () => {
    // No metadata at all (e.g. the detailed lookup failed).
    expect(portOptionLabel('COM3')).toBe('COM3');
    expect(portOptionLabel('COM3', undefined)).toBe('COM3');
    // A kind but no product name.
    expect(portOptionLabel('COM1', { kind: 'pci' })).toBe('COM1');
    expect(portOptionLabel('COM9', { kind: 'unknown' })).toBe('COM9');
  });

  it('treats an empty product string as absent', () => {
    expect(portOptionLabel('COM3', { kind: 'usb', product: '' })).toBe('COM3');
    expect(portOptionLabel('COM3', { kind: 'usb', product: null })).toBe('COM3');
  });

  it('lets Bluetooth win over a stale product name', () => {
    // Should not happen, but if a Bluetooth entry carried a product string
    // the Bluetooth label is the more useful one.
    expect(portOptionLabel('COM7', { kind: 'bluetooth', product: 'Something' })).toBe('COM7 — Bluetooth');
  });
});
