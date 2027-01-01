# Burning

An ECU has two memories.

- **Working memory** is what the engine runs on. Your changes go there at once, so you can feel them straight away. It is empty after the power goes off.
- **Permanent memory** keeps the tune with the power off. **Burn** copies the working memory into it.

## How to burn

Press **Burn** in the title bar, or ⌘B (Ctrl+B). The button is filled while something isn't burned, and the status bar says "Not burned".

Turning the ignition off without burning loses nothing for good: the project has kept your changes. The next time you connect, LibreTune shows that the ECU's tune differs and offers to write yours.

## When to burn

- When you are happy with a change, not after every one. Not burning is an easy way out of an experiment: turn the ignition off and the ECU is back to its last burned tune.
- With the engine off, if you can. Some ECUs stop for a moment while they write.
- Always before you turn the ignition off after a session.

LibreTune asks if you quit, disconnect or close the project with changes that aren't burned.
