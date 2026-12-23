# ECU Settings

Everything that isn't a table or a curve is a page of settings, opened from the sidebar. The pages come from your ECU's definition.

## Working with a page

- A change is written when you leave the field or press Enter. There is no OK button.
- A value outside its limits is held to the nearest one, and a note says so.
- A greyed-out setting depends on another. Find it with ⌘K (Ctrl+K) to see what it needs.
- **?** beside a setting shows what the definition says about it.
- **Needs a power cycle** means the ECU reads the setting only when it starts. Burn, then turn the ignition off and on.

A table or curve inside a page can be edited there, or opened in a tab of its own.

## Buttons that send commands

Some pages have buttons that make the ECU do something at once, such as firing an injector for a bench test. The first press warns you, because these go straight to the ECU and can move real parts. **Always Allow** stops the question for that button.

## Pins used twice

If two features are set to the same pin, LibreTune asks before it burns.
