# Math Channels & Expression Engine

LibreTune includes a powerful runtime expression engine that powers **Math Channels** (OutputChannels). This system allows the ECU definition (INI) to define complex calculated values derived from raw ECU sensor data.

## Overview

Math Channels are defined in the `[OutputChannels]` section of the INI file. They differ from raw channels (which read bytes directly from memory) in that they are computed on the host computer.

**Key Features:**
- **Standard Math**: Addition, subtraction, multiplication, division, modulo.
- **Bitwise Operations**: AND (`&`), OR (`|`), XOR (`^`), Left Shift (`<<`), Right Shift (`>>`).
- **Comparisons**: Greater (`>`), Less (`<`), Equal (`==`), Not Equal (`!=`), etc.
- **Logical Operators**: AND (`&&`), OR (`||`), NOT (`!`).
- **Ternary Operator**: Conditional assignment (`condition ? true_val : false_val`).
- **Functions**: Built-in library of mathematical and utility functions.

## Expression Syntax

Expressions are written in standard infix notation. Variable names refer to other Output Channels or Constants.

### Examples
```ini
; Simple arithmetic
dutyCycle = { (pw * rpm) / 1200 }

; Conditional logic (Ternary)
engineState = { rpm > 500 ? (tps > 80 ? 3 : 1) : 0 }

; Bitwise operations
fanStatus = { (outputs & 4) != 0 }

; Function calls
smoothedAfr = { round(afr) }
```

## Built-in Functions

The expression engine supports the following functions:

### Mathematical
| Function | Description | Example |
|----------|-------------|---------|
| `min(a, b)` | Returns smaller value | `min(clt, 100)` |
| `max(a, b)` | Returns larger value | `max(tps, 0)` |
| `abs(x)` | Absolute value | `abs(map - baro)` |
| `round(x)` | Round to nearest integer | `round(lambda * 100)` |
| `sqrt(x)` | Square root | `sqrt(x_sq)` |
| `log(x)` | Natural logarithm | `log(pressure)` |
| `exp(x)` | Exponential (e^x) | `exp(factor)` |
| `sin(x)`, `cos(x)`, `tan(x)` | Trigonometry (radians) | `sin(angle)` |

### System & Utility
| Function | Description | Example |
|----------|-------------|---------|
| `timeNow()` | Current system time (ms) | `timeNow() / 1000` |
| `isOnline()` | Returns 1 if connected, 0 otherwise | `isOnline()` |
| `isNaN(x)` | Returns 1 if value is NaN | `isNaN(sensor)` |

### Conditional (Legacy)
| Function | Description | Example |
|----------|-------------|---------|
| `if(cond, true, false)` | Equivalent to ternary | `if(rpm>0, 1, 0)` |

## Editing Math Channels

Channels defined in the INI are read-only. To add your own without editing
the INI, use the **Math Channels** editor:

```
Tools → Math Channels
```

Channels you define here are evaluated by the same engine as the INI's own,
so they can be used in gauges, the status bar, dashboards, and other
expressions. They are stored with the project, not written to the ECU.

### The Editor

- **Defined Channels** — the list on the left. **Add** creates a channel;
  select one to edit, delete, or save it.
- **Name and Expression** — the channel's identifier and its formula, in the
  [syntax](#expression-syntax) above.
- **Validation** — the expression is checked as you type. A syntax error is
  shown immediately and the channel cannot be saved until it is fixed.

### Unknown Channels Read Zero

An expression can be syntactically valid and still name a channel the loaded
INI does not declare. Such a channel is **not an error** — it evaluates to
`0` at runtime, silently, which can hide a mistyped name behind a plausible-
looking number. The editor flags them:

> Unknown channel: `map2` — will read 0 at runtime

The names it flags are listed so the typo is visible before the channel is
saved. Either correct the name or confirm that the channel exists on your
ECU's firmware.

### Live Preview

Below the expression, the editor shows the expression's **current value**
against the live ECU data, with its units:

```
= 103.4 kPa
```

It also lists the inputs the value was computed from. Without a connected
ECU the preview reads *connect to an ECU for a live value* — the expression
can still be saved. The preview is a check on the formula, not a substitute
for confirming the result on a gauge.

### Autocomplete

As you type an identifier, the editor offers the channel names — the INI's
output channels and the math channels — that match what you have typed so
far. **↑** and **↓** move the highlight through the suggestions, **Tab** or
**Enter** accepts the highlighted one, and **Esc** closes the list. This is
the quickest way to avoid the unknown-channel problem above.

### Importing and Exporting

- **Export** saves every defined channel to a JSON file
  (`math_channels.json`), so a set of channels can be kept with a tune or
  shared.
- **Import** loads channels from such a file. Each channel is validated on
  the way in: ones that fail (a syntax error, a duplicate name) are
  reported by name, and the rest are imported. A file that is not a JSON
  array of channels is rejected as a whole.

## Evaluation Order

The **Evaluator** determines the correct order of operations automatically. You do not need to manually order channels in the INI file.
1.  **Raw Channels** are read from the ECU memory block.
2.  **Math Channels** are computed in passes:
    *   **Pass 1**: Channels depending only on raw values.
    *   **Pass 2**: Channels depending on Pass 1 results.
    *   **Pass 3**: Deeply nested dependencies.

Circular dependencies (e.g., `A = B + 1` and `B = A + 1`) will result in `NaN` (Not a Number) or fallback to 0.

## Performance

Expressions are parsed once when the ECU definition is loaded and cached. Evaluation at runtime is highly optimized to handle hundreds of channels at 100Hz+ without significant CPU load.
