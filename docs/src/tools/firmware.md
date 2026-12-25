# Firmware

**Tools › Update ECU Firmware…** writes new firmware to boards with an STM32 processor, such as rusEFI, FOME and epicEFI boards. For a Speeduino, use its own loader.

**A failed write can leave the ECU unable to start.** Do it on the bench or with the car parked, on a good cable, and with a computer that won't go to sleep.

## Before you start

1. **File › Export Tune…**, so you have the tune as a file.
2. For FOME, rusEFI and epicEFI, LibreTune finds the firmware for your board. For other firmware, get the file for **exactly your board** from its publisher, and its definition file.

## Updating

1. Connect to the ECU with its USB cable and switch the engine off.
2. Choose the method, if the page offers one:
   - **OpenBLT** is the usual way. LibreTune talks to the bootloader on the board itself, so there is nothing to install.
   - **DFU** uses the chip's own USB loader and a program from others; **Flash tools** has a link if it is missing.
3. Under **Releases**, press **Download** beside the one you want (see below), or choose a firmware file you have:
   - For OpenBLT, the one whose name ends in `_update.srec`, such as `fome_update.srec`.
   - For DFU, a `.hex` or a `.bin`. dfu-util takes only the `.bin`. LibreTune reads from a `.bin` where it belongs on the chip, and asks only if the file doesn't say.
4. Press **Write firmware** and confirm. The ECU restarts into its bootloader and the connection drops.
5. Leave it plugged in and powered until the write is done. After an OpenBLT update LibreTune connects again on its own; after DFU, unplug the ECU and plug it back in.

**If an OpenBLT update stops halfway**, the ECU stays in its bootloader. Plug it in and press **Write firmware** again; you don't need to connect first.

The new firmware needs its new definition. LibreTune notices that they don't match and helps you find it.

## Releases

For FOME, rusEFI and epicEFI, the page lists the project's releases that have a build for your board, and nothing for other boards. FOME's and rusEFI's come from GitHub, epicEFI's from its [firmware page](https://www.epicefi.com/firmware/). The board comes from the connected ECU, or from your project's definition when it isn't connected; its name is under the list. **On your ECU** marks the release the ECU runs now.

- A release with no mark is a stable one. **Pre-release** means the project is still trying it out. rusEFI's **Nightly** builds are made every night from work in progress. epicEFI has no stable releases, only a **Daily build** on most days; LibreTune lists the newest eight.
- **Download** fetches the release, checks it and picks its file for the method in use. The definition comes with it and goes into your project after the update. Downloads are kept, so you can go back to one with **Use**, also from an older release.
- The arrow opens the release notes; epicEFI's builds have none of their own. Read them first: an update can change settings.
- If the project no longer builds for your board, the page says so and shows the last releases that did.

A few boards have no OpenBLT update file; LibreTune says so, and DFU works for them. epicEFI's builds are all for DFU, and each is a download of about 115 MB.

## Recovery

If the ECU no longer starts, put the board into DFU mode by hand (usually by holding the button marked PROG while you power it) and use **Recovery**. **Tools › Enter DFU Mode…** does the same for a board that still runs.

Recovery writes the bootloader and the application. If your firmware's `.bin` holds both, as FOME's `fome.bin` does, choose just that file.
