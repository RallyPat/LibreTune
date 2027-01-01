# Loading and Exporting

## Loading a tune

**File › Load Tune…** (⌘O, Ctrl+O) replaces the project's tune with one from another project or from a file (`.msq` or `.json`). The tune you had is kept in the project's restore points first, and Undo brings it back. With an ECU connected, LibreTune offers to write and burn the loaded tune. After **Not Now** the ECU still runs its own, and changes wait until you [pick one of the two](../getting-started/connecting.md#when-the-ecus-tune-is-different).

With an ECU connected, LibreTune then asks whether to write the loaded tune to it.

**Look hard at a tune from somebody else's engine.** Injector size, trigger settings and pins belong to their engine, not yours. To take only parts of it, use [Tune File Diff](./comparing.md).

## A tune from another firmware version

If the tune was saved with another version of the definition, a report shows what that means:

- **Moved**: found by name, nothing to do.
- **Changed type or size** and **Changed scale or offset**: read as well as they could be. Check these.
- **New in this definition**: these keep the values they had.
- **Not in this definition**: left out.

## Exporting

**File › Export Tune…** (⇧⌘S, Ctrl+Shift+S) saves the tune as a file, to share or keep as a backup. The project stays as it is.
