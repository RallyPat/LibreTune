# Installation

There is no stable release of this version yet, so download the newest nightly build for your computer:

- **Windows:** [LibreTune for Windows](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-windows-x86_64.exe). It runs without installing.
- **Mac with Apple Silicon** (M1 or newer): [LibreTune for Apple Silicon](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-macos-apple-silicon.dmg)
- **Mac with Intel:** [LibreTune for Intel Macs](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-macos-intel.dmg)
- **Linux:** [AppImage](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-linux-x86_64.AppImage) for any distribution, or [.deb](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-linux-x86_64.deb) for Debian and Ubuntu

To go back to an older build, look on [the page of its month](https://github.com/RallyPat/LibreTune/releases?q=%22Nightly+builds%22). The date is in the file's name.

## Windows

The program isn't signed yet, so Windows may warn the first time you open it. Press **More info**, then **Run anyway**.

## macOS

If macOS refuses to open LibreTune because it can't check who made it, open **System Settings**, then **Privacy & Security**, and press **Open Anyway** beside LibreTune's message.

## Linux

Make the AppImage executable before you start it:

```bash
chmod +x LibreTune-nightly-linux-x86_64.AppImage
```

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
