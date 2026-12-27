# Lua Scripts

rusEFI, FOME and epicEFI boards can run a small Lua script of yours. **Tools › ECU Lua Editor** edits it.

![The Lua editor: the reference, the script and what the ECU prints.](../screenshots/lua.png)

## Changing the script

1. The editor reads the script from the ECU when it opens. **Read from ECU** does it again.
2. Edit it. The editor completes function names (Tab), explains the one under the pointer, and underlines what the ECU would refuse.
3. **Send to ECU** writes the script, burns it, and starts it again.

The **Output** pane shows what the script prints. If it stops with an error, the line is marked.

## A first script

```lua
function onTick()
  if getSensor("Rpm") > 3000 then
    print("over 3000")
  end
end
```

`onTick` runs over and over. The reference beside the editor lists the other functions.

## Which functions your ECU has

They differ between firmwares and versions. The note under the reference says where its list comes from:

- **FOME and rusEFI:** the firmware's own source, of the day yours was built. LibreTune downloads it from GitHub once and keeps it. Without internet you get the list that comes with LibreTune, which may be newer or older than your firmware.
- **epicEFI:** the same, read from the firmware bundle of that day on epicEFI's firmware page. LibreTune takes only the few files it needs, not the whole bundle. Bundles from before the middle of September 2026 have no source in them, so older firmware gets the list that comes with LibreTune.

A function listed under **Not described yet** is in your firmware, but LibreTune can't explain it yet. Some boards leave functions out to save space.

## Take care

A script can switch outputs and change fuel and timing while the engine runs. Try it with the engine off first.

The [assistant](../assistant/assistant.md) can write a script into the editor. It never sends it; only you do.
