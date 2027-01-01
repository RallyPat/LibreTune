# Firmware

**Tools › Update ECU Firmware…** writes new firmware to boards with an STM32 processor, such as rusEFI, FOME and epicEFI boards. For a Speeduino, use its own loader.

**A failed write can leave the ECU unable to start.** Do it on the bench or with the car parked, on a good cable, and with a computer that won't go to sleep.

## Before you start

1. **File › Export Tune…**, so you have the tune as a file.
2. Get the firmware for **exactly your board** from the firmware's publisher, and its definition file.

## Updating

1. Connect to the ECU with its USB cable and switch the engine off.
2. Choose the method, if the page offers one:
   - **OpenBLT** is the usual way. LibreTune talks to the bootloader on the board itself, so there is nothing to install.
   - **DFU** uses the chip's own USB loader and a program from others; **Flash tools** has a link if it is missing.
3. Choose the firmware file from the release:
   - For OpenBLT, the one whose name ends in `_update.srec`, such as `fome_update.srec`.
   - For DFU, a `.hex` or a `.bin`. LibreTune reads from a `.bin` where it belongs on the chip, and asks only if the file doesn't say.
4. Press **Write firmware** and confirm. The ECU restarts into its bootloader and the connection drops.
5. Leave it plugged in and powered until the write is done. After an OpenBLT update LibreTune connects again on its own; after DFU, unplug the ECU and plug it back in.

**If an OpenBLT update stops halfway**, the ECU stays in its bootloader. Plug it in and press **Write firmware** again; you don't need to connect first.

The new firmware needs its new definition. LibreTune notices that they don't match and helps you find it.

## Recovery

If the ECU no longer starts, put the board into DFU mode by hand (usually by holding the button marked PROG while you power it) and use **Recovery**. **Tools › Enter DFU Mode…** does the same for a board that still runs.

Recovery writes the bootloader and the application. If your firmware's `.bin` holds both, as FOME's `fome.bin` does, choose just that file.
