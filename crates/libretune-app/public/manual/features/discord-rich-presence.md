# Discord Rich Presence

LibreTune can show what it is doing on your **Discord profile** — the
"Playing LibreTune" line with a status under it, for example:

```
Playing LibreTune
  Tuning Miata NA6
  3,240 rpm · 85 kPa · AFR 14.2 · 89°C        12:34 elapsed
```

It is **off by default** and opt-in. Nothing about it is public beyond your
own profile: it talks only to the Discord desktop app on the same computer
and never touches a bot, a token, or an internet API.

## Enabling it

1. Run the **Discord desktop app** and sign in (the browser client has no
   local RPC; the mobile apps do not either).
2. In LibreTune, open **Tools → Settings** and scroll to **Discord Rich
   Presence** on the General tab.
3. Tick **Show LibreTune on my Discord profile**.

The label next to the checkbox says which state it is in:

| Label | Meaning |
|---|---|
| **Connected to Discord** | The status is live on your profile. |
| **Discord not running** | LibreTune could not find the Discord app. It keeps retrying (every few seconds at first, backing off to once a minute), and connects on its own when Discord starts or restarts. |
| **Disabled** | The feature is switched off. |

The controls apply the moment you use them rather than on **OK** — each one
starts, stops or reconfigures a real background task. The setting is
remembered, so a profile left enabled restarts on the next launch.

## What the status shows

The status is visible to anyone who can see your Discord profile — friends
and anyone in a shared server — so the content is deliberately narrow. You
pick one of two **detail levels**:

- **Modest** (default) — the project name and engine speed only:
  `Tuning <project>` / `3,240 rpm`.
- **Rich** — adds manifold pressure, air-fuel ratio and coolant temperature:
  `3,240 rpm · 85 kPa · AFR 14.2 · 89°C`.

Either way, it **never** includes file paths, serial port names, tune
contents or anything else that could identify a machine or a person. With no
ECU connected the status reads `ECU disconnected` rather than showing stale
numbers, and with no project open it says `Tuning No project`. In **Demo
mode** the headline is `Demo mode` — demo mode closes the open project on
purpose, and naming the demo is more honest than reading as if the project
had gone missing.

Each line is capped at 128 characters (Discord's limit) and the status is
sent at most once every four seconds, which stays well inside Discord's
rate limit of 15 updates a minute.

## How it works

Rich Presence is not an internet API. The Discord desktop client runs a
small local server on a named pipe (Windows:
`\\.\pipe\discord-ipc-N`) or a Unix socket (Linux and macOS:
`$XDG_RUNTIME_DIR/discord-ipc-N`, falling back through `TMPDIR`, `TMP`,
`TEMP` and `/tmp`). LibreTune opens the first one that answers, performs a
handshake naming its Discord application, and then sends a `SET_ACTIVITY`
frame whenever the status text changes.

Because the connection is to the local client, there is nothing to sign in
to and no token to store. Closing Discord drops the pipe; LibreTune notices
on its next send and reconnects when the client comes back.

The implementation lives in `crates/libretune-backend/src/discord/`:

- `ipc.rs` — the wire format (a `u32` opcode, a `u32` length, JSON) and a
  blocking client for the pipe.
- `presence.rs` — turning live channels into the two status lines, and the
  128-byte cap.
- `task.rs` — the background task: the four-second throttle, the reconnect
  backoff, and a clean clear of the activity on shutdown.
- `control.rs` — the settings toggle and the `Backend` methods the Settings
  dialog calls.

## For maintainers: the Discord application

Rich Presence is attributed to a Discord **application** identified by its
Application ID, compiled into LibreTune as `DISCORD_APPLICATION_ID` in
`task.rs`. LibreTune's application is the one named "LibreTune" at
<https://discord.com/developers/applications>; its ID is an identifier,
not a secret, and is sent in the clear to the local client.

If it ever has to be recreated (a new owner, a deleted application), the
steps are:

1. Go to <https://discord.com/developers/applications> and click **New
   Application**. Name it "LibreTune".
2. Copy the **Application ID** from the General Information page and paste it
   into the constant. A test pins that it is all digits, so a stray space
   or quote in the paste is caught before it can masquerade as a handshake
   refusal at runtime.
3. On the same application, open **Rich Presence → Art Assets** and upload
   the LibreTune logo (`branding/libretune-logo.png`) with the key
   `libretune`. The status refers to that key for its large icon. Until
   the asset is uploaded the status still works, just without an icon.

No approval process is needed: Discord's tester restriction applies to the
authenticated RPC commands (reading guilds, posting messages and so on), not
to setting a user's own activity. The application does not need to be public.

## Troubleshooting

**The label says "Discord not running" but Discord is open.**
Make sure it is the desktop app, not the browser client, and that it is the
same user session as LibreTune (on Linux, a Discord started under a
different `XDG_RUNTIME_DIR` — for instance from a different user or a
flatpak sandbox — puts its socket somewhere LibreTune will not look).

**The status does not change.**
It only updates when the text changes, and at most once every four
seconds. With the ECU disconnected the line is fixed at `ECU disconnected`
by design.

**The status lingers after I close LibreTune.**
LibreTune clears the activity on a clean exit. If it was killed, Discord
drops the status on its own within a minute or so.
