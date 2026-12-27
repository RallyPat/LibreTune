# Sound Alerts

LibreTune can play a sound when a value passes a gauge's limit, so you don't have to watch the screen while driving. It is off until you turn it on in **Settings › Sound alerts**.

It helps you notice. It doesn't protect the engine: set protection up in the ECU, which works without a laptop.

## What you hear and see

- A **warning** is two soft notes, once.
- A **danger** is a fast run of high notes. It sounds again every few seconds until the value is back or you mute it.

A bar over the status bar names the channel, with its value and the limit. While you record, each alert also puts a marker in the log.

Press **M**, the bar's **Mute**, or **ECU › Mute Alerts** to silence the alerts that are on. An alert sounds again if it gets worse, or if it comes back after it was over.

## Which channels

Coolant temperature, oil pressure, battery voltage, knock and mixture are on by themselves, if your ECU's definition has a limit for them. Turn any other channel with a limit on or off in the list.

The limits are the ones in the ECU's definition. Limits you change on a dashboard card change only that card.

## When it stays quiet

- With the engine stopped or cranking, and for the first 5 seconds after it starts.
- When a value passes its limit for less than a second.
- **Coolant** and **knock** only count above their limit, and **oil pressure** only below.
- **Mixture** only counts when it is lean with the throttle at least 40 % open. Lifting off reads lean too.
- A sensor that has read exactly 0 since you connected counts as not fitted.

## No sound?

Press **Test Warning** in **Settings › Sound alerts**, and check the computer's own volume. On Linux, LibreTune uses `pw-play`, `paplay` or `aplay`, one of which most desktops have.
