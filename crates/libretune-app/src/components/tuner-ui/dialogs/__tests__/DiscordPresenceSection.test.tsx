import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { asDiscordStatus, describeLink, DiscordPresenceSection } from '../DiscordPresenceSection';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const connected: ReturnType<typeof asDiscordStatus> = {
  enabled: true,
  connected: true,
  detail: 'modest',
  last_error: null,
};

describe('asDiscordStatus', () => {
  it('accepts a well-formed status', () => {
    expect(asDiscordStatus(connected)).toEqual(connected);
  });

  it('falls back to disabled for undefined or malformed values', () => {
    for (const bad of [undefined, { enabled: 'yes' }, { connected: true }, null]) {
      const got = asDiscordStatus(bad);
      expect(got.enabled).toBe(false);
      expect(got.connected).toBe(false);
      expect(got.detail).toBe('modest');
    }
  });
});

describe('describeLink', () => {
  it('names each state', () => {
    expect(describeLink({ ...connected, enabled: false })).toBe('Disabled');
    expect(describeLink(connected)).toBe('Connected to Discord');
    expect(describeLink({ ...connected, connected: false })).toMatch(/^Discord not running/);
  });
});

describe('DiscordPresenceSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('renders the status the backend reports', async () => {
    vi.mocked(invoke).mockResolvedValue(connected);

    render(<DiscordPresenceSection />);

    await screen.findByText('Connected to Discord');
    expect(screen.getByRole('checkbox')).toBeChecked();
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('discord_status');
  });

  it('survives a stubbed status instead of crashing the dialog', async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);

    render(<DiscordPresenceSection />);

    await screen.findByText('Disabled');
    expect(screen.getByRole('checkbox')).not.toBeChecked();
    expect(screen.getByRole('combobox')).toBeDisabled();
  });

  it('enables and disables through the backend, updating the status line', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'discord_status') return asDiscordStatus({ enabled: false, connected: false, detail: 'modest' });
      if (cmd === 'discord_set_enabled') {
        return connected;
      }
      throw new Error(`unexpected ${String(cmd)}`);
    });

    render(<DiscordPresenceSection />);

    await screen.findByText('Disabled');
    fireEvent.click(screen.getByRole('checkbox'));

    await screen.findByText('Connected to Discord');
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('discord_set_enabled', { enabled: true });
  });

  it('changes the detail level only through its own command', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'discord_status') return connected;
      if (cmd === 'discord_set_detail_level') {
        return asDiscordStatus({ ...connected, detail: (args as { level: string }).level });
      }
      throw new Error(`unexpected ${String(cmd)}`);
    });

    render(<DiscordPresenceSection />);

    await screen.findByText('Connected to Discord');
    fireEvent.change(screen.getByRole('combobox'), { target: { value: 'rich' } });

    await waitFor(() =>
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('discord_set_detail_level', { level: 'rich' }),
    );
    expect(screen.getByRole('combobox')).toHaveValue('rich');
  });

  it('shows the failure reason and keeps the control usable', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'discord_status') return asDiscordStatus({ enabled: false, connected: false, detail: 'modest' });
      throw new Error('pipe busy');
    });

    render(<DiscordPresenceSection />);

    await screen.findByText('Disabled');
    fireEvent.click(screen.getByRole('checkbox'));

    await screen.findByRole('alert');
    expect(screen.getByRole('alert')).toHaveTextContent('pipe busy');
    await waitFor(() => expect(screen.getByRole('checkbox')).toBeEnabled());
  });

  it('shows why Discord is not running when there is a reason', async () => {
    vi.mocked(invoke).mockResolvedValue({
      ...connected,
      connected: false,
      last_error: 'Discord is not running (no IPC pipe answered)',
    });

    render(<DiscordPresenceSection />);

    await screen.findByText(/no IPC pipe answered/);
    expect(screen.getByText(/Discord not running/)).toBeInTheDocument();
  });
});
