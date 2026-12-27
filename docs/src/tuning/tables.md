# Tables

Open a table from the sidebar, or with ⌘K (Ctrl+K). The grid shows the values over their two axes, coloured from low to high. The cell the engine is in has a ring, with a trail of where it has been.

## Changing values

Select a cell, or drag over several. Shift+click adds a block. Then:

| To | Do |
|----|----|
| Type a value | Just type, then Enter. Every selected cell takes it. Esc leaves them as they were. |
| Go up or down a little | `.` and `,` move by one of the last digit shown; with Shift, by ten |
| Set all cells to one value | `=` |
| Multiply | `*` |
| Add or take away | **Add…** in the toolbar; a minus takes away |
| Fill between the corners | `/`, or `H` across the rows and `V` down the columns |
| Smooth towards the neighbours | `S` |
| Copy and paste | ⌘C and ⌘V (Ctrl+C, Ctrl+V), also to and from a spreadsheet |

Values are held to the limits the definition gives, and a line under the grid says how many cells reached them. That line also warns when a change is unusually large, to catch a mistyped amount. **Settings › Tables** sets what counts as large.

**Undo** (⌘Z, Ctrl+Z) works across the whole tune, not only this table.

## Following the engine

- **F** shows or hides the live position and its trail.
- **G** jumps to the cell the engine is in.

When a log is open, tables can follow its cursor instead. See [Reading a Log](../watching/reading-a-log.md).

## Locking cells

Right-click and choose **Lock**. Locked cells are skipped by every change, by paste and by AutoTune, until you unlock them. They stay locked when you reopen the project.

## The axes

Double-click a bin on an axis to change it. Bins have to stay in order.

**⋯ › Re-bin…** changes many at once. Leave **Move the values onto the new bins** on, and the table keeps its shape: each cell gets the value the old table had at that place.

## Other views

- **3D** draws the table as a surface, with the lowest bins in front. Drag to turn it, scroll to zoom; arrows and typing work as in the grid.
- **Slice** draws the row and column of the selected cell as lines, against what they were when you opened the table. Good for spotting bumps.

## The ⋯ menu

- **Load Table from File…** and **Save Table to File…** use `.table` files, which registered TS can read too. The size has to match.
- **Put the First Bin at the Bottom** (or **Top**) turns the grid the other way up. It goes for every table, and is also in **Settings › Tables**.
- **Generate…** makes a starting table from a few things about the engine. For the whole tune, see [Base Map](./base-map.md).
- **Set Table Size…** appears when the firmware lets you change it. With an ECU connected, do it with the engine off; LibreTune refuses it while the engine runs, and so does Undo if it would change the size back. The definition also has to be the one made for the ECU's firmware version.

**Back to When Opened** puts back the values the table had when you opened it.
