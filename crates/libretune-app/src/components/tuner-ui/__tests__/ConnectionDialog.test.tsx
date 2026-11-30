import { render, screen, fireEvent } from '@testing-library/react';
import { vi } from 'vitest';

import { ConnectionDialog } from '../Dialogs';

describe('ConnectionDialog', () => {
  it('calls onRuntimePacketModeChange when user selects a different mode', async () => {
    const onChange = vi.fn();

    render(
      <ConnectionDialog
        isOpen={true}
        onClose={() => {}}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
        runtimePacketMode={'Auto'}
        onRuntimePacketModeChange={onChange}
      />
    );

    // The dialog uses non-associated <label> elements, so find the select by role
    const selects = screen.getAllByRole('combobox');
    // The runtime packet select contains the option with value 'Auto'
    const runtimeSelect = selects.find(s => s.querySelector('option[value="Auto"]')) as HTMLSelectElement;
    expect(runtimeSelect).toBeInTheDocument();

    // Trigger change event (userEvent.selectOptions may not trigger in all environments)
    fireEvent.change(runtimeSelect, { target: { value: 'ForceOCH' } });

    expect(onChange).toHaveBeenCalledWith('ForceOCH');
  });

  it('shows a short explanation of OCH in the connection dialog', () => {
    render(
      <ConnectionDialog
        isOpen={true}
        onClose={() => {}}
        ports={[]}
        selectedPort={''}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    expect(screen.getByText(/On-Controller Block Read/)).toBeInTheDocument();
    expect(screen.getByText(/ochGetCommand/)).toBeInTheDocument();
  });

  it('auto-closes when connection succeeds', () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    // Initially, onClose should not be called
    expect(onClose).not.toHaveBeenCalled();

    // Simulate successful connection
    rerender(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={true}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    // After connection succeeds, onClose should be called automatically
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('auto-closes as soon as connection succeeds, even while syncing', () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    // Connected + still syncing (parent passes connecting || syncing)
    rerender(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={true}
        connecting={true}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('stays open when connection does not succeed', () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={false}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    rerender(
      <ConnectionDialog
        isOpen={true}
        onClose={onClose}
        ports={['/dev/ttyUSB0']}
        selectedPort={'/dev/ttyUSB0'}
        baudRate={115200}
        timeoutMs={2000}
        connected={false}
        connecting={true}
        onPortChange={() => {}}
        onBaudChange={() => {}}
        onTimeoutChange={() => {}}
        onConnect={() => {}}
        onDisconnect={() => {}}
        onRefreshPorts={() => {}}
      />
    );

    expect(onClose).not.toHaveBeenCalled();
  });

  describe('port transport labels', () => {
    const base = {
      isOpen: true,
      onClose: () => {},
      baudRate: 115200,
      timeoutMs: 2000,
      connected: false,
      connecting: false,
      onPortChange: () => {},
      onBaudChange: () => {},
      onTimeoutChange: () => {},
      onConnect: () => {},
      onDisconnect: () => {},
      onRefreshPorts: () => {},
    };

    /** The port picker: the only combobox with an option whose value is a COM port. */
    function portSelect(): HTMLSelectElement {
      const s = screen
        .getAllByRole('combobox')
        .find((el) => Array.from(el.querySelectorAll('option')).some((o) => /^COM\d+$/.test(o.value)));
      if (!s) throw new Error('port picker not rendered');
      return s as HTMLSelectElement;
    }

    it('shows the bare port name when no transport is known', () => {
      render(
        <ConnectionDialog
          {...base}
          ports={['COM3', 'COM7']}
          selectedPort={'COM3'}
        />
      );
      const options = Array.from(portSelect().querySelectorAll('option'));
      expect(options.map((o) => o.textContent)).toEqual(['COM3', 'COM7']);
    });

    it('labels Bluetooth and USB ports but keeps the option VALUE the bare name', () => {
      // Callers receive e.target.value; it must stay exactly the port name or
      // connecting would be handed "COM7 — Bluetooth".
      render(
        <ConnectionDialog
          {...base}
          ports={['COM3', 'COM7']}
          selectedPort={'COM3'}
          portDetails={{
            COM3: { kind: 'usb', product: 'USB Serial Port' },
            COM7: { kind: 'bluetooth' },
          }}
        />
      );
      const options = Array.from(portSelect().querySelectorAll('option'));
      expect(options.map((o) => o.textContent)).toEqual(['COM3 — USB Serial Port', 'COM7 — Bluetooth']);
      expect(options.map((o) => o.value)).toEqual(['COM3', 'COM7']);
    });

    it('ignores transport entries for ports that are not in the list', () => {
      // A stale detail for a port that has since been unplugged must not add an option.
      render(
        <ConnectionDialog
          {...base}
          ports={['COM3']}
          selectedPort={'COM3'}
          portDetails={{ COM99: { kind: 'bluetooth' } }}
        />
      );
      expect(Array.from(portSelect().querySelectorAll('option')).map((o) => o.value)).toEqual(['COM3']);
    });

    it('explains pairing only while a Bluetooth port is the selected one', () => {
      const details = { COM3: { kind: 'usb' as const }, COM7: { kind: 'bluetooth' as const } };
      const { rerender } = render(
        <ConnectionDialog {...base} ports={['COM3', 'COM7']} selectedPort={'COM3'} portDetails={details} />
      );
      expect(screen.queryByText(/paired with this computer/i)).toBeNull();

      rerender(
        <ConnectionDialog {...base} ports={['COM3', 'COM7']} selectedPort={'COM7'} portDetails={details} />
      );
      expect(screen.getByText(/paired with this computer/i)).toBeInTheDocument();
    });

    it('drops the pairing hint once connected', () => {
      render(
        <ConnectionDialog
          {...base}
          connected={true}
          ports={['COM7']}
          selectedPort={'COM7'}
          portDetails={{ COM7: { kind: 'bluetooth' } }}
        />
      );
      expect(screen.queryByText(/paired with this computer/i)).toBeNull();
    });
  });
});
