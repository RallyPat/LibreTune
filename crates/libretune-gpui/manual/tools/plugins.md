# Plugins

A plugin is a small add-on that runs inside LibreTune, in a sandbox. **Tools › Plugins…**, then **Add a plugin file…**, takes a `.wasm` file.

## Permissions

You choose what a plugin may do when you add it. Nothing is ticked to begin with:

- read tables
- read and write settings
- read live channels
- ask for actions, which are listed but not run

A plugin can't burn, use the network or read your files. Settings it writes go to the ECU like your own changes, not burned, and Undo takes them back.

Only add plugins from people you trust. The sandbox protects your computer; a wrong value in the tune is still a wrong value.

Plugins stay until you quit LibreTune.

## Writing one

The developer documentation is [on GitHub](https://github.com/RallyPat/LibreTune/blob/main/docs/src/technical/plugin-system.md).
