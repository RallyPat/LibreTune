# Installation

Download the newest release for your computer from [GitHub](https://github.com/RallyPat/LibreTune/releases). LibreTune runs on Windows, macOS and Linux.

## macOS

If macOS refuses to open LibreTune because it can't check who made it, open **System Settings**, then **Privacy & Security**, and press **Open Anyway** beside LibreTune's message.

## Linux

Your user needs permission to use serial ports. On Debian and Ubuntu:

```bash
sudo usermod -a -G dialout $USER
```

On Arch the group is `uucp`. Log out and in again afterwards.

If you skip this, LibreTune tells you when it connects, with the command for your system.

## USB drivers

Most boards need none. The ones that do are usually Arduino-style boards with a CH340 chip, on Windows and older versions of macOS: if no port shows up when you plug the ECU in, install the CH340 driver.

Also try another cable. Many USB cables only charge and carry no data.

## Updates

LibreTune looks for a newer version when it starts and tells you if there is one. **Tools › Check for Updates…** asks at once and shows what is new.
