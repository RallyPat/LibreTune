# Importing a TS Project

LibreTune can take over a project made with registered TS.

1. Press **File › Import TS Project…** and pick the project's folder.
2. Check what was found: the definition, the tune, restore points, PC variables and the connection.
3. Press **Import**.

Everything is copied into a new LibreTune project. The folder you picked isn't changed, so you can go on using it.

## What else can come along

- **Dashboards**: ⋯ › **Import Dashboards…** on the Dashboard takes `.dash` files, several at once.
- **Logs**: **Open a log file…** on the Log page takes `.mlg`, `.msl` and `.csv`. It can also [convert a STAG-300 recording to CSV](../watching/logging.md#stag-300-recordings-experimental).
- **Single tables**: a table's ⋯ menu takes `.table` files.

## Digitronic DGI backups (experimental)

**File › Digitronic DGI…** opens a separate offline editor. **Try demo**
shows synthetic data with export disabled. Select **Open UST or OSC…** to
inspect a backup from DGI or [a recording](../watching/logging.md#stag-300-recordings-experimental).

For a `.ust` backup, choose a group and select a setting or cell. Enter the
new value using the displayed step, then press **Apply** or Enter. Grid numbers
are zero-based indices in file order. The multiplier graph compares the draft
with the opened backup. Controller codes are read-only.

Select **changed** to review old and new values. **Undo** takes back one
change and **Revert all** restores the opened backup. **Settings CSV…** exports
the comparison. **Save UST copy…** requires a new file name. Closing the
dialog keeps the draft in this window. Save it before quitting LibreTune.
The editor leaves the open project and controller alone.

The reader targets the 700-byte StagUstV2 revision 2 layout and the tagged
NoweUstV2 layout for StagUst_TKontrolerStag_v2. Field meanings, units and
limits are inferred. Limits check the representation only. The reader keeps
unrecognized extension bytes without interpreting them. Compatibility with
real DGI backups is unverified. Keep the original and compare an exported
copy with it in DGI offline before relying on any values.

## Both programs and one ECU

Only one program can use the ECU's port at a time. Disconnect in one before you connect in the other.
