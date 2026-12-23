# CAN Traffic and Data Link

## CAN traffic

**Tools › CAN Traffic Monitor (SLCAN)** shows what is on a CAN bus, through a separate SLCAN adapter on its own port. The ECU's connection isn't touched.

1. Pick the adapter's port and the bus speed, usually 500 kbit/s in a car.
2. Press **Listen**.

The list at the side has every ID and how often it is sent. Click one to see only that. Filter by an ID or by bytes, and save the frames as text.

If nothing arrives, check the bus speed, then the wiring: a CAN bus needs a 120 Ω resistor at each end.

## Data link

**Tools › Data Link** shows how well the connection to the ECU works: reads a second, failed reads, and how the live values are read. Look here when gauges are slow or stop.

A few skipped reads are normal while a table is written or a logger runs. Many failed ones point at the cable, noise or a Bluetooth link at its limit.
