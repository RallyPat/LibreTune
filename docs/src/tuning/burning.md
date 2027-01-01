# Burning

An ECU has two memories.

- **Working memory** is what the engine runs on. Your changes go there at once, so you can feel them straight away. It is empty after the power goes off.
- **Permanent memory** keeps the tune with the power off. **Burn** copies the working memory into it.

## How to burn

Press **Burn** in the title bar, or ⌘B (Ctrl+B). The button is filled while something isn't burned, and the status bar says "Not burned".

Turning the ignition off without burning loses nothing for good: the project has kept your changes. The next time you connect, LibreTune shows that the ECU's tune differs and offers to write yours.

The first burn after connecting writes every part of the tune, because the ECU can't say what was burned before. With some ECUs that takes longer than the ones after it: up to half a minute if it has many pages.

A Speeduino writes a burn a little at a time while the engine runs, so there it can take several seconds. LibreTune waits until all of it is written: leave the ignition on until it says "Burned to the ECU".

If you connect again to an ECU that stayed on, "Not burned" comes back when it still runs changes you made before.

## If a burn fails

LibreTune says "Burned to the ECU" only once the ECU has confirmed it. If the ECU reports an error or doesn't answer, you see that instead, and the tune stays marked as not burned. The engine may well be running the change; it is lost when the ECU turns off. Check the connection and burn again. (Older firmware without a checksum on the link doesn't confirm a burn, so there LibreTune can't tell.)

## When to burn

- When you are happy with a change, not after every one. Not burning is an easy way out of an experiment: turn the ignition off and the ECU is back to its last burned tune.
- With the engine off, if you can. Some ECUs stop for a moment while they write.
- Always before you turn the ignition off after a session.

LibreTune asks if you quit or disconnect with changes that aren't burned.
