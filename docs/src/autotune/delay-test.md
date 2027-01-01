# AFR Delay Test

**Tools › AFR Delay Test…** measures how long the wideband takes to see a change in fuel. AutoTune uses the answer to credit each reading to the right cell.

## What it does to the engine

It adds a little fuel for a moment, never takes any away, and times the wideband. To do that it borrows the last cell of the warm-up curve in the ECU's working memory and puts it back after each step. Nothing is burned.

## Running it

1. Warm the engine up fully.
2. Hold a steady speed, on a dyno or a closed road.
3. Press **Start the Test** and keep holding. A step during which the throttle moved or the fuel was cut is drawn but left out: it isn't counted or used for the delay.
4. Do the same at another speed and load. More exhaust flow gives a shorter delay.
5. With four tests or more, in different places, press **Use in AutoTune**.

## If a test gives no delay

The reason is shown with it. "Baseline unstable" means the mixture wandered before the step: hold steadier. "No AFR response detected" means the step was too small to see, or the wideband isn't reading.
