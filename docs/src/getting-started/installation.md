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

LibreTune looks for a newer version when it starts. If there is one, a bar under the title bar offers it and stays until you answer:

- **Update and restart** downloads it, checks that it is genuine, and opens LibreTune again as the new version. It asks first if your tune isn't burned or a log is running.
- **Later** closes the bar. **Update available** in the status bar brings it back, and so does the next start.
- **What's new** shows the changes.

A nightly build is offered newer nightlies, and the next release once it is out. A release is offered releases only.

**Tools › Check for Updates…** looks at once.

To have updates installed by themselves, turn on **Install updates automatically** in **Settings › About**. It is off to begin with. LibreTune then downloads a new version in the background, tells you, and installs it when you quit. It never restarts by itself. If you installed the Windows `.msi`, click **Restart now** instead, because Windows asks for an administrator.

A copy installed from a `.deb` can't replace itself. It gets a **Download** button.
