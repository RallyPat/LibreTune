/**
 * DiscordPresenceSection — Settings → General → Discord Rich Presence.
 *
 * Shows what LibreTune is doing on the user's Discord profile. The toggle
 * and the detail level apply immediately rather than on OK/Apply, like the
 * MCP server controls: each change starts, stops or reconfigures a real
 * background task, and the status line ("Connected to Discord" / "Discord
 * not running") is only truthful if it reflects the task's current link.
 *
 * The status is visible to anyone who can see the user's profile, so the
 * detail on offer is deliberately narrow (see `presence.rs` in the backend)
 * and the feature is opt-in.
 */
import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { FormField } from '../../common';

/** Mirrors the Rust `DiscordStatus`. */
interface DiscordStatus {
  enabled: boolean;
  /** Whether the task is talking to a Discord client right now. */
  connected: boolean;
  /** "modest" | "rich". */
  detail: string;
  last_error?: string | null;
}

type DetailLevel = DiscordStatus['detail'];

const DISABLED: DiscordStatus = { enabled: false, connected: false, detail: 'modest' };

const DETAIL_OPTIONS: ReadonlyArray<{ value: DetailLevel; label: string; hint: string }> = [
  {
    value: 'modest',
    label: 'Modest — project and engine speed only',
    hint: 'Recommended. Your Discord profile shows the project name and RPM, nothing else.',
  },
  {
    value: 'rich',
    label: 'Rich — RPM, load, AFR and coolant',
    hint: 'Adds live MAP, air-fuel ratio and coolant temperature to the status line.',
  },
];

/**
 * Accept a status only if it actually is one. The backend always returns a
 * well-formed `DiscordStatus`, but a stubbed `invoke` (tests) or a command
 * that was never registered resolves to `undefined`, and rendering
 * `status.enabled` off that takes the whole Settings dialog down with it.
 */
export function asDiscordStatus(value: unknown): DiscordStatus {
  const candidate = value as Partial<DiscordStatus> | undefined;
  if (
    candidate &&
    typeof candidate.enabled === 'boolean' &&
    typeof candidate.connected === 'boolean' &&
    typeof candidate.detail === 'string'
  ) {
    return {
      enabled: candidate.enabled,
      connected: candidate.connected,
      detail: candidate.detail,
      last_error: candidate.last_error ?? null,
    };
  }
  return DISABLED;
}

/** The one-line summary of the link, for the status line. */
export function describeLink(status: DiscordStatus): string {
  if (!status.enabled) return 'Disabled';
  if (status.connected) return 'Connected to Discord';
  return 'Discord not running — it will connect when Discord starts';
}

export function DiscordPresenceSection() {
  const [status, setStatus] = useState<DiscordStatus>(DISABLED);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const current = await invoke('discord_status');
        if (!cancelled) setStatus(asDiscordStatus(current));
      } catch (e) {
        if (!cancelled) setError(String(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  /** Run one command, surfacing its error instead of throwing into the dialog. */
  const run = useCallback(async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  const toggle = (enabled: boolean) =>
    run(async () => {
      setStatus(asDiscordStatus(await invoke('discord_set_enabled', { enabled })));
    });

  const setDetail = (detail: DetailLevel) =>
    run(async () => {
      setStatus(asDiscordStatus(await invoke('discord_set_detail_level', { level: detail })));
    });

  return (
    <>
      <h3 style={{ marginTop: '1.5rem', marginBottom: '0.5rem' }}>Discord Rich Presence</h3>
      <span className="dialog-form-note">
        Shows what LibreTune is doing on your Discord profile. It talks only to the Discord app on
        this computer — no bot, token or account link. Anyone who can see your profile can see the
        status, so it shows no file paths or serial ports. Applies immediately, not on OK.
      </span>

      <FormField
        label="Show LibreTune on my Discord profile"
        help="Off by default. Needs the Discord desktop app running; it reconnects on its own when Discord starts or restarts."
      >
        {(id) => (
          <label className="dialog-checkbox-option" style={{ display: 'inline-flex', gap: '0.4rem' }}>
            <input
              id={id}
              type="checkbox"
              checked={status.enabled}
              disabled={busy}
              onChange={(e) => toggle(e.target.checked)}
            />
            <span>{describeLink(status)}</span>
          </label>
        )}
      </FormField>

      <FormField label="Detail level" help={DETAIL_OPTIONS.find((o) => o.value === status.detail)?.hint}>
        {(id) => (
          <select
            id={id}
            value={status.detail}
            disabled={busy || !status.enabled}
            onChange={(e) => setDetail(e.target.value as DetailLevel)}
          >
            {DETAIL_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        )}
      </FormField>

      {status.enabled && status.last_error && !status.connected && (
        <span className="dialog-form-note" style={{ color: 'var(--color-text-secondary, #999)' }}>
          {status.last_error}
        </span>
      )}

      {error && (
        <span className="dialog-form-note" role="alert" style={{ color: 'var(--color-error, #d33)' }}>
          {error}
        </span>
      )}
    </>
  );
}

export default DiscordPresenceSection;
