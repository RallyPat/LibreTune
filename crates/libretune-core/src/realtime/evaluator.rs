//! Derived-channel evaluator.
//!
//! This is a transform layer, not part of the streaming/transport stack: it
//! takes a snapshot of raw output channels (already decoded from the ECU) plus
//! the loaded `EcuDefinition`, and produces additional computed channels
//! (e.g. AFR from lambda, derived ratios). Multi-pass dependency resolution
//! lets computed channels reference each other.

use crate::ini::EcuDefinition;
use std::collections::HashMap;

/// Real-time data evaluator handles computing derived channels
pub struct Evaluator {
    /// Cached list of computed channel names to iterate over
    /// We use a fixed iteration order, but evaluate multiple times to resolve dependencies
    computed_channel_names: Vec<String>,
}

impl Evaluator {
    /// Create a new evaluator for the given ECU definition
    pub fn new(def: &EcuDefinition) -> Self {
        let mut computed = Vec::new();

        for (name, ch) in &def.output_channels {
            // An expression scale (`fuelLoad`'s `{fuelLoadFeedBack}`) names
            // computed channels, so it settles in the same passes they do.
            if ch.is_computed() || ch.has_dynamic_scale() {
                computed.push(name.clone());
            }
        }

        // Sort for deterministic behavior
        computed.sort();

        Self {
            computed_channel_names: computed,
        }
    }

    /// Process raw data and produce a full map of output channels
    ///
    /// # Arguments
    /// * `raw_data` - Raw byte buffer from ECU
    /// * `def` - ECU definition
    ///
    /// # Returns
    /// Map of channel name -> value (including both raw and computed)
    pub fn process(&self, raw_data: &[u8], def: &EcuDefinition) -> HashMap<String, f64> {
        // Start with empty values (or base context if we added it, but for now empty)
        let mut values = HashMap::new();

        // 1. Parse all raw (non-computed) channels from data block
        for (name, ch) in &def.output_channels {
            if !ch.is_computed() {
                if let Some(val) = ch.parse(raw_data, def.endianness) {
                    values.insert(name.clone(), val);
                }
            }
        }

        // 2. Evaluate computed channels
        // We do 3 passes to handle dependencies (e.g. Duty depends on PW, Duty% depends on Duty)
        // This is a simple alternative to topological sorting and robust against cycles
        for _ in 0..3 {
            let mut changes = 0;

            for name in &self.computed_channel_names {
                if let Some(ch) = def.output_channels.get(name) {
                    // Evaluate using current values as context
                    // This allows a channel to see values computed earlier in this loop or previous passes
                    if let Some(val) = ch.parse_with_context(raw_data, def.endianness, &values) {
                        // Check if value is new or changed significantly
                        let update = match values.get(name) {
                            None => true,
                            Some(old_val) => (old_val - val).abs() > 1e-7,
                        };

                        if update {
                            values.insert(name.clone(), val);
                            changes += 1;
                        }
                    }
                }
            }

            // If no changes occurred in this pass, we are stable
            if changes == 0 {
                break;
            }
        }

        values
    }
}

#[cfg(test)]
mod dynamic_scale_tests {
    use super::*;

    /// `fuelLoad` and `fuelLoadFeedBack` verbatim from Speeduino master
    /// `reference/speeduino.ini` (speeduino/speeduino@af8563d), with
    /// `algorithm` moved into the runtime block so the test needs no tune.
    const INI: &str = r#"
[MegaTune]
signature = "speeduino test"
[Constants]
endianness = little
[OutputChannels]
ochBlockSize = 4
algorithm         = scalar,   U08,     0, "", 1.000, 0.000
fuelLoad          = scalar,   S16,     2, { bitStringValue( algorithmUnits , algorithm  ) }, {fuelLoadFeedBack}, 0.000
fuelLoadFeedBack  = { ((algorithm == 0) || (algorithm == 2)) ? 1.000 : 0.250 }
fuelLoadDoubled   = { fuelLoad * 2 }
"#;

    fn run(algorithm: u8, raw_load: i16) -> HashMap<String, f64> {
        let def = EcuDefinition::from_str(INI).expect("INI parses");
        let [lo, hi] = raw_load.to_le_bytes();
        Evaluator::new(&def).process(&[algorithm, 0, lo, hi], &def)
    }

    /// Speeduino's `getLoad()` returns `TPS * 2` for LOAD_SOURCE_TPS
    /// (`speeduino/load_source.h`), where TPS counts 0.5 % steps: raw 400 is
    /// 100 % throttle, which is why the INI scales by 0.25.
    #[test]
    fn alpha_n_load_uses_the_inis_expression_scale() {
        let v = run(1, 400);
        assert_eq!(v.get("fuelLoad"), Some(&100.0));
        // Channels computed from fuelLoad see the scaled value too.
        assert_eq!(v.get("fuelLoadDoubled"), Some(&200.0));
    }

    #[test]
    fn speed_density_load_is_unscaled_kpa() {
        assert_eq!(run(0, 95).get("fuelLoad"), Some(&95.0));
    }
}
