# Supported ECUs

LibreTune reads the ECU's INI definition and builds its menus from it. Any ECU with such a file may work; these are the ones it is made for.

| ECU | Tables and settings | Live values, logging, AutoTune | Console and Lua |
|-----|------|------|------|
| Speeduino | Yes | Yes | No |
| rusEFI | Yes | Yes | Yes |
| FOME | Yes | Yes | Yes |
| epicEFI | Yes | Yes | Yes |
| MegaSquirt MS2, MS3 | Experimental | Experimental | No |

MegaSquirt support is experimental: it follows the definition files and hasn't been tried on a real ECU yet. Save a backup of the ECU's tune with your usual software first, and check what LibreTune writes.

rusEFI, FOME and epicEFI are separate projects with separate definitions. One's definition doesn't fit another's firmware.

## Where definitions come from

- With a new project, LibreTune finds the one for the ECU that is plugged in.
- **File › Search for INI Online…** lists what the firmware projects publish.
- Or take the `.ini` that came with your firmware and import it in **Settings › ECU definitions**.

## Something is missing from the menus

Trigger patterns, boards and features come from the firmware. If your trigger pattern isn't in the list, the firmware doesn't have it, and a newer firmware may. LibreTune can't add it.
