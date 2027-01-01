# Reviewing the Changes

When a session stops with changes, the tab shows them for you to take or turn down. **Nothing has been written yet.**

![A review: the changes on the table, why samples were left out, and the picked cell.](../screenshots/autotune-review.png)

## Going through them

- The grid shows the **Changes**, the **Coverage** (samples behind each cell) or the values **Before**.
- Click a cell, or go from one to the next with the arrows beside it. **Accept** writes that cell, **Reject** leaves it out, **Lock** keeps AutoTune out of it from now on.
- **Smooth the Changes** evens each change with its neighbours'.
- **Accept N Changes** takes all that are left. **Reject All** takes none.

Accepting writes the cells to the ECU's working memory. All of them together are one step in the history, so one Undo takes them back. Nothing is burned until you press Burn.

## What ends a review

The changes are worked out from the tune they were driven on. Change a cell yourself, or undo one, and its proposal goes. While AutoTune runs, it carries on from the cell's new value. Open or close a project, load another tune or change the table's RPM or load axis, and AutoTune stops and all its proposals go. Reconnecting to the ECU keeps them.

## What to be wary of

- **A cell far from its neighbours.** A fuel table is smooth. A single spike is usually a bad sample, not a real need.
- **Few samples.** Hatched cells are guesses. Drive there again.
- **Large changes everywhere in one direction.** Look for one cause first: injector size, fuel pressure, or the wideband's calibration.
- **Leaner at high load.** Make sure before you accept it.
