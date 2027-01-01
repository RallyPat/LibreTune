# Firmware

**Tools › Update ECU Firmware…** writes new firmware to boards with an STM32 processor, such as rusEFI, FOME and epicEFI boards. For a Speeduino, use its own loader.

**A failed write can leave the ECU unable to start.** Do it on the bench or with the car parked, on a good cable, and with a computer that won't go to sleep.

## Before you start

1. **File › Export Tune…**, so you have the tune as a file.
2. For FOME and rusEFI, LibreTune finds the firmware for your board. For other firmware, get the file for **exactly your board** from its publisher, and its definition file.

## Updating

1. Connect to the ECU with its USB cable and switch the engine off.
2. Choose the method, if the page offers one:
   - **OpenBLT** is the usual way. LibreTune talks to the bootloader on the board itself, so there is nothing to install.
   - **DFU** uses the chip's own USB loader, which works on any board, also with a broken bootloader. LibreTune writes to it itself. Windows and Linux may need one step first: see [Setting up DFU](#setting-up-dfu).
3. Under **Releases**, press **Download** beside the one you want (see below), or choose a firmware file you have:
   - For OpenBLT, the one whose name ends in `_update.srec`, such as `fome_update.srec`.
   - For DFU, a `.hex`, `.bin`, `.srec` or `.dfu`. LibreTune reads from a `.bin` where it belongs on the chip, and asks only if the file doesn't say.
4. Press **Write firmware** and confirm. The ECU restarts into its bootloader and the connection drops.
5. Leave it plugged in and powered until the write is done; LibreTune stays open until then. After an OpenBLT update LibreTune connects again on its own; after DFU, unplug the ECU and plug it back in.

**If an OpenBLT update stops halfway**, the ECU stays in its bootloader. Plug it in and press **Write firmware** again; you don't need to connect first.

**If a DFU update stops halfway**, the firmware is incomplete and the ECU won't start until it is written again. If the board kept its power, press **Write firmware** again. If it lost power, put it into DFU mode by hand first (see [Recovery](#recovery)). The DFU loader is part of the chip, so a failed write can't damage it.

The new firmware needs its new definition. LibreTune notices that they don't match and helps you find it.

## Releases

For FOME and rusEFI, the page lists the project's releases from GitHub that have a build for your board, and nothing for other boards. The board comes from the connected ECU, or from your project's definition when it isn't connected; its name is under the list. **On your ECU** marks the release the ECU runs now.

- A release with no mark is a stable one. **Pre-release** means the project is still trying it out. rusEFI's **Nightly** builds are made every night from work in progress.
- **Download** fetches the release, checks it and picks its file for the method in use. The definition comes with it and goes into your project after the update. Downloads are kept, so you can go back to one with **Use**, also from an older release.
- The arrow opens the release notes. Read them first: an update can change settings.
- If the project no longer builds for your board, the page says so and shows the last releases that did.
- **Write firmware** waits for a download to finish, and names the file it is about to write.

A few boards have no OpenBLT update file; LibreTune says so, and DFU works for them.

epicEFI has no list yet. Get the file from epicEFI and use **Choose…**.

## Setting up DFU

- **macOS**: nothing to do.
- **Windows** may need a driver for a board in DFU mode. [STM32CubeProgrammer](https://www.st.com/en/development-tools/stm32cubeprog.html) installs one.
- **Linux**: the `.deb` sets it up. With the AppImage, allow your user to write to boards in DFU mode, once:

  ```bash
  echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="0483", ATTR{idProduct}=="df11", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-libretune-dfu.rules
  sudo udevadm control --reload
  ```

  Then unplug the board and put it back in DFU mode.

If LibreTune still can't open the board, it uses STM32CubeProgrammer or dfu-util when you have one of them, and says so in the log.

Leave only one board in DFU mode plugged in. In that mode a board doesn't say which one it is, so LibreTune won't write if it sees several.

## Recovery

If the ECU no longer starts, put the board into DFU mode by hand (usually by holding the button marked PROG while you power it) and use **Recovery**. **Tools › Enter DFU Mode…** does the same for a board that still runs, and closes the connection.

Recovery writes the bootloader and the application. If one file holds both, as FOME's `fome.bin` does, choose just that file.

**Erase the whole chip first** also removes the tune stored on the ECU. Write it back from the file you exported.
