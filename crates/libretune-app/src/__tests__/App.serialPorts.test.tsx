import { render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// Mock Tauri APIs before App is imported (it is imported dynamically in each test).
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ setTitle: vi.fn().mockResolvedValue(undefined) }),
}));

import { LoadingProvider } from '../contexts/LoadingContext';
import { ToastProvider } from '../contexts/ToastContext';
import { UnitPreferencesProvider } from '../contexts/useUnitPreferences';
import { invoke } from '@tauri-apps/api/core';
import { setupTauriMocks, tearDownTauriMocks } from '../test-utils/tauriMocks';

/**
 * How App enumerates serial ports.
 *
 * `fetchSerialPorts` asks the backend for ports WITH transport metadata (so the
 * picker can label Bluetooth / USB) and derives the plain name list from it.
 * These tests mount the real App and look at what was actually invoked.
 */
describe('App serial port enumeration', () => {
  beforeEach(() => {
    vi.resetAllMocks();
  });
  afterEach(() => {
    tearDownTauriMocks();
  });

  const base = {
    init_ini_repository: undefined,
    list_repository_inis: [],
    list_projects: [],
    get_settings: { runtime_packet_mode: 'Auto', units_system: 'metric' },
    get_current_project: null,
    get_connection_status: { state: 'Disconnected', has_definition: false },
    get_protocol_defaults: { default_baud_rate: 115200, timeout_ms: 2000 },
    get_status_bar_defaults: [],
    get_available_channels: [],
    get_menu_tree: [],
    get_searchable_index: {},
    get_hotkey_bindings: {},
    is_onboarding_completed: true,
  };

  async function mountApp() {
    const { default: App } = await import('../App');
    const utils = render(
      <LoadingProvider>
        <ToastProvider>
          <UnitPreferencesProvider>
            <App />
          </UnitPreferencesProvider>
        </ToastProvider>
      </LoadingProvider>,
    );
    // Let App's initialisation effects run to completion.
    await waitFor(() => expect(invoke).toHaveBeenCalledWith('is_onboarding_completed'));
    return utils;
  }

  it('enumerates once via the detailed command and does not also call the name-only one', async () => {
    setupTauriMocks({
      ...base,
      get_serial_ports_detailed: [
        { name: 'COM3', kind: 'usb', product: 'USB Serial Port' },
        { name: 'COM7', kind: 'bluetooth' },
      ],
    });
    const { unmount } = await mountApp();
    try {
      await waitFor(() => expect(invoke).toHaveBeenCalledWith('get_serial_ports_detailed'));
      expect(invoke).not.toHaveBeenCalledWith('get_serial_ports');
    } finally {
      unmount();
    }
  });

  it('falls back to the name-only command when the detailed one fails', async () => {
    // An older or misconfigured backend: the detailed command rejects. The
    // helper wraps responses in Promise.resolve(), which adopts a rejected
    // promise, so this makes exactly that one command fail while every other
    // command keeps its normal default.
    setupTauriMocks({
      ...base,
      get_serial_ports_detailed: Promise.reject(new Error('command not found')),
      get_serial_ports: ['COM3'],
    });
    const { unmount } = await mountApp();
    try {
      await waitFor(() => expect(invoke).toHaveBeenCalledWith('get_serial_ports'));
      const detailedCalls = vi.mocked(invoke).mock.calls.filter((c) => c[0] === 'get_serial_ports_detailed');
      const fallbackCalls = vi.mocked(invoke).mock.calls.filter((c) => c[0] === 'get_serial_ports');
      expect(detailedCalls.length).toBeGreaterThan(0);
      expect(fallbackCalls.length).toBeGreaterThan(0);
    } finally {
      unmount();
    }
  });
});
