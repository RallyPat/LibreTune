# MCP Server

LibreTune can let AI programs on this computer, such as Claude Code or Claude Desktop, read the open tune through the [Model Context Protocol](https://modelcontextprotocol.io).

**They can't change the tune or burn.** They read, and if you allow it they can propose a Lua script for you to review. The server is off until you turn it on, and other computers can't reach it.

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

Values are in the ECU's own units, whatever units you chose to see.

## Lua scripts

For ECUs that run Lua, the other app can also read what it needs to write a script for yours:

| Tool | Gives |
|------|-------|
| `read_lua_script` | The script, its size and the most the ECU keeps |
| `read_lua_context` | The sensor and channel names, script settings, CAN settings, and the pins in use |
| `read_lua_reference` | The Lua functions the firmware has (for epicEFI, rusEFI's as a guide) |
| `check_lua_script` | Mistakes in a script, by line; nothing runs |

With **Propose configuration changes** chosen in **Settings › AI Assistant**, it gets one more, `propose_lua_script`. The script appears in the [Lua editor](../tools/lua.md) with its lines marked green, for you to accept or reject. Accepting only keeps it in the editor: **Send to ECU** stays yours to press. After changing this setting, reconnect the other app so it sees the new tool.

Read a script before you send it. It can drive outputs and change fuel and spark.

## When it doesn't work

- **401 Unauthorized**: the token was renewed. Copy the command again.
- **It won't start**: another program uses the port. Pick another one, from 1024 up.
