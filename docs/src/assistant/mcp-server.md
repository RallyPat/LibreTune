# MCP Server

LibreTune can let AI programs on this computer, such as Claude Code or Claude Desktop, read the open tune through the [Model Context Protocol](https://modelcontextprotocol.io).

**The server is off by default and listens on this computer only.** A client with the token can read the entire tune and project logs. Depending on your permissions it may also suggest a Lua script or edit an offline copy. MCP cannot replace the active tune, write to the ECU or burn changes.

## Turning it on

In **Settings › AI Assistant**, switch on the MCP server. It stays on for the next start. The settings show its port, its token and a command ready to copy.

## Claude Code

Copy the command from the settings, with the token in it, and run it in a terminal. It looks like this:

```bash
claude mcp add --transport http libretune http://127.0.0.1:8765/mcp \
  --header "Authorization: Bearer TOKEN"
```

## Claude Desktop

It can't send the token by itself, so it goes through `mcp-remote`, which needs Node.js. In its configuration file:

```json
{
  "mcpServers": {
    "libretune": {
      "command": "npx",
      "args": ["mcp-remote", "http://127.0.0.1:8765/mcp", "--allow-http",
               "--transport", "http-only",
               "--header", "Authorization:${AUTH_HEADER}"],
      "env": { "AUTH_HEADER": "Bearer TOKEN" }
    }
  }
}
```

## What it can read

| Tool | Gives |
|------|-------|
| `list_tables` | The tables, what each is for, and their sizes |
| `read_table` | A table's values, axes and units |
| `read_constant` | A setting's value, limits and choices |
| `list_features` | The settings that switch features on and off |
| `summarize_tune_context` | How far the mixture is off, and where data is missing |
| `tune_health_check` | An overall score for a table |
| `get_realtime_snapshot` | The sensors now; needs a connection |
| `query_datalog` | A log's channels, summed up or its last rows |
| `read_tune_page` | Settings in name order, including active and draft values, table bindings, shapes, choices, limits and units |
| `read_live_channels` | A full frame of live channels with available units, including computed channels and aliases |
| `list_project_logs` | Saved logs in the open project's `datalogs` folder |
| `read_log_page` | All channels and timestamps for a page of samples from a listed file or the current recording |

Values are in the ECU's own units, whatever units you chose to see.

For either page tool, start with `offset` 0 and follow `next_offset` until it is null. The default `limit` is 32 and the maximum is 128. For a log, use the listed file's `name` or leave it out for the current recording. Each row has `seconds` and a `values` array in `channels` order. For a tune, pass the returned `revision` on subsequent pages. Refresh from the start if it changes.

## Editing an offline copy

Open a project and load its tune. In **Settings › AI Assistant**, keep **Read only** for inspection. **Propose tune changes** enables edits to fixed-size table cells. **Propose configuration changes** also allows numeric scalar changes. Reconnect the client after changing permissions so it sees the new tool.

1. Read the draft values and revision with `read_tune_page`. The usual `read_table` and `read_constant` tools still refer to the active tune.
2. Call `stage_tune_edits` with that `revision` and an `edits` array of 1–16 changes. Each entry supplies the constant's `name`, its previous draft value in `old` and the requested `value`. For table data, supply `index`, the zero-based position in the flattened draft array. An invalid or stale edit rejects the whole batch. Protected settings, unresolved ranges, bit fields, strings, axes, dynamic tables and PC variables are excluded.
3. Under **Other apps (MCP)**, click **Refresh draft**. By default, one batch waits for review. Check every old and new value, then choose **Accept in copy** or **Reject**. Read the new revision before sending another batch.
4. To let clients edit this copy directly, turn on **Allow edits without review on this offline copy**. This affects all clients with the token. Only the desktop can enable this mode. Refresh to see the latest status before saving.
5. **Save new MSQ** writes a new `MCP-….msq` file in the project folder. Review it separately before use. **Discard copy** clears the changes and restores review mode.

The copy lives in memory. Export it before changing the source tune, closing the project, renewing the token, stopping MCP or quitting LibreTune. These actions reset the draft. Only give the token to clients you trust with your tune and logs.

## Lua scripts

For ECUs that run Lua, the other app can also read what it needs to write a script for yours:

| Tool | Gives |
|------|-------|
| `read_lua_script` | The script, its size and the most the ECU keeps |
| `read_lua_context` | The sensor and channel names, script settings, CAN settings, and the pins in use |
| `read_lua_reference` | The Lua functions the firmware has |
| `check_lua_script` | Mistakes in a script, by line; nothing runs |

With **Propose configuration changes** chosen in **Settings › AI Assistant**, it gets one more, `propose_lua_script`. The script appears in the [Lua editor](../tools/lua.md) with its lines marked green, for you to accept or reject. Accepting only keeps it in the editor: **Send to ECU** stays yours to press. After changing this setting, reconnect the other app so it sees the new tool.

Read a script before you send it. It can drive outputs and change fuel and spark.

## When it doesn't work

- **401 Unauthorized**: the token was renewed. Copy the command again.
- **It won't start**: another program uses the port. Pick another one, from 1024 up.
