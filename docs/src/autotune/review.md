# Reviewing the Changes

When a session stops with changes, the tab shows them for you to take or turn down. **Nothing has been written yet.**

![A review: the changes on the table, why samples were left out, and the picked cell.](../screenshots/autotune-review.png)

## Going through them

- The grid shows the **Changes**, the **Coverage** (samples behind each cell) or the values **Before**.
- Click a cell, or go from one to the next with the arrows beside it. **Accept** writes that cell, **Reject** leaves it out, **Lock** keeps AutoTune out of it from now on.
- **Smooth the Changes** evens each change with its neighbours'.
- **Accept N Changes** takes all that are left. **Reject All** takes none.

Accepting writes the cells to the ECU's working memory. All of them together are one step in the history, so one Undo takes them back. Nothing is burned until you press Burn.

## What to be wary of

- **A cell far from its neighbours.** A fuel table is smooth. A single spike is usually a bad sample, not a real need.
- **Few samples.** Hatched cells are guesses. Drive there again.
- **Large changes everywhere in one direction.** Look for one cause first: injector size, fuel pressure, or the wideband's calibration.
- **Leaner at high load.** Make sure before you accept it.
