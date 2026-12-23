# Math Channels

A math channel is a value worked out from others. It behaves like one the ECU sends: you can put it on a dashboard, log it, and use it in filters and in other math channels.

**Tools › Math Channels…**, then **New channel**. Give it a name, a unit and a formula. The page shows its value now and over the last 30 seconds, and where it is used.

## Examples

| For | Formula |
|-----|---------|
| Boost in kPa | `max(map - baro, 0)` |
| Difference from the target | `afr - afrTarget` |
| 1 at full throttle, else 0 | `tps > 90 ? 1 : 0` |

The names are your ECU's own, so they differ between firmwares. The editor completes them as you type.

**A name that doesn't exist reads 0.** The editor underlines it. Check before you trust the number.

## What a formula can use

- `+ - * / %` and brackets
- `< > <= >= == !=`, and `&&`, `||`, `!`
- `condition ? a : b`
- `min`, `max`, `abs`, `round`, `floor`, `ceil`, `sqrt`, `pow`, `log` (natural), `exp`
- `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, in radians
- `&`, `|`, `^`, `<<`, `>>` for the bits of a status value

## Sharing them

Export and Import use a JSON file. Channels are saved with the project and never sent to the ECU.
