# Sensor Calibration

A calibration tells the ECU what a sensor's voltage means. Do these before you tune: every table is looked up with what the sensors say.

## Throttle

**Tools › Calibrate Throttle Sensor…**, with the ignition on and the engine off:

1. Leave the pedal alone and press **Capture** at Throttle closed.
2. Press the pedal to the floor and press **Capture** at Throttle wide open.
3. **Save**, then burn.

## Wideband

The AFR calibration page is in your ECU's menus, if its definition has one. Pick your wideband controller, or enter two points from its manual: a voltage and the AFR it stands for.

**Correct against a reference** is for when the controller's own display and the ECU disagree. Enter what each shows, at one or two points.

## Coolant and intake air

Also in the ECU's menus. Pick the sensor from the definition's list, or type three points or more from its datasheet: a temperature and its resistance. The page draws the curve through them.

## Writing it

These two are written to a place of their own in the ECU, not to the tune, so they aren't in the tune's history. Write them **with the engine off**.

On most connections LibreTune reads the calibration back and says "Written and checked". On older protocols it can't, so check that the gauge reads sensibly afterwards.
