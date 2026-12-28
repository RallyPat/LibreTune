# Firmware

**Tools › Update ECU Firmware…** writes new firmware to boards with an STM32 processor, such as rusEFI, FOME and epicEFI boards. For a Speeduino, use its own loader.

**A failed write can leave the ECU unable to start.** Do it on the bench or with the car parked, on a good cable, and with a computer that won't go to sleep.

## Before you start

1. **File › Export Tune…**, so you have the tune as a file.
2. Get the firmware for **exactly your board** from the firmware's publisher, and its definition file.
3. Check **Flash tools** on the page. LibreTune uses programs from others to write; a missing one has a link. dfu-util writes `.bin` and `.dfu` files; for a `.hex` you need STM32CubeProgrammer.
4. Turn the engine off. LibreTune won't start an update while it runs.

## Updating

1. Choose the firmware file: a `.hex`, or a `.bin`. LibreTune reads from a `.bin` where it belongs on the chip, and asks only if the file doesn't say.
2. Press **Write firmware** and confirm. The ECU restarts into its bootloader and the connection drops.
3. Leave it plugged in and powered until it has connected again.

LibreTune stops before anything is written if the file says it is for another board than yours. Not every firmware file says so: check it yourself too.

The new firmware needs its new definition. If the file for your board is in the same folder as the firmware, LibreTune copies it into the project. Otherwise it notices that they don't match and helps you find it.

## Recovery

If the ECU no longer starts, put the board into DFU mode by hand (usually by holding the button marked PROG while you power it) and use **Recovery**. **Tools › Enter DFU Mode…** does the same for a board that still runs.

Recovery writes the bootloader and the application. If your firmware's `.bin` holds both, as FOME's `fome.bin` does, choose just that file.
