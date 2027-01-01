# History and Checkpoints

There is no Save. Every change to the tune is kept in the project within seconds, and the history remembers what it was before.

## Undo

⌘Z and ⇧⌘Z (Ctrl+Z and Ctrl+Shift+Z) undo and redo across the whole tune, whichever table or page the change was made in.

A tune can hold settings by name only: a new one, one another program saved, or one whose definition was changed, as long as no ECU was read since. Changes to those settings can't be undone yet, and the history says so. Connect the ECU once, and from then on they can.

## The history

**File › Tune History…** lists the changes by day, the newest first: what each one touched, and whether it was you, AutoTune, the assistant, or a loaded tune. Burns and connections are marked too.

Pick an entry and press **Go Back Here** to return the tune to that point. The later entries stay, marked "Undone", until you change something, so you can come forward again.

With the ECU connected, going back also writes the older values to it. Burn to keep them.

## Checkpoints

A checkpoint is a named point in the history. Press ⌘S (Ctrl+S), or **File › Add Checkpoint…**, and call it something you will recognise: "before the dyno", "runs well on E10".

Make one before you try something you aren't sure of.
