//! The mixture AutoTune measures, on the scale of the targets it is held
//! against. An ECU's AFR channel is not always that: rusEFI, FOME and
//! epicEFI give lambda times the fuel's own stoichiometric ratio (9 on E85),
//! while their AFR table is petrol's, where 14.7 is lambda 1 on any fuel.

use std::collections::HashMap;

use libretune_core::autotune::{LAMBDA_AFR_THRESHOLD, STOICH_AFR};
use libretune_core::ini::EcuDefinition;
use libretune_core::tune::{TuneCache, TuneFile};

use crate::cache_read::read_constant_from_cache_or_tune;
use crate::string_context::referenced_identifiers;

/// Lambda, by the names ECUs give it.
const LAMBDA: &[&str] = &["lambda", "lambdaValue", "lambdaValues1", "lambda1"];
/// The ECU's AFR.
const AFR: &[&str] = &["afr", "AFR", "afr1", "AFRValue"];
/// Lambda on petrol's AFR scale, whatever the fuel.
const PETROL_AFR: &str = "afrGasolineScale";
/// The stoichiometric ratio of the fuel in the tank, live.
const LIVE_STOICH: &str = "stoichiometricRatio";

/// Every channel name [`MixtureSource::read`] may look for, besides the
/// definition's own.
pub(crate) fn channels() -> impl Iterator<Item = &'static str> {
    LAMBDA
        .iter()
        .chain(AFR)
        .copied()
        .chain([PETROL_AFR, LIVE_STOICH])
}

/// How a session reads the measured mixture.
#[derive(Debug, Clone, Default)]
pub struct MixtureSource {
    /// The channel the definition's `[VeAnalyze]` names.
    pub(crate) declared: Option<String>,
    /// The AFR that is lambda 1 on the ECU's AFR channel, from its setting.
    stoich: Option<f64>,
    /// The targets are in the ECU's own AFR, as Speeduino's AFR table is:
    /// its AFR channel is held against them as it reads. Otherwise they are
    /// lambda, or petrol's AFR.
    own_afr: bool,
}

impl MixtureSource {
    /// For targets as `target_table` has them (empty: one petrol AFR
    /// everywhere).
    pub(crate) fn new(
        def: &EcuDefinition,
        cache: Option<&TuneCache>,
        tune: Option<&TuneFile>,
        target_table: &[Vec<f64>],
    ) -> Self {
        let rusefi_like = def.output_channels.contains_key("AFRValue");
        // `stoich` counts only where the definition itself divides the AFR
        // by it, as Speeduino's does.
        let divides = def
            .output_channels
            .get("lambda")
            .and_then(|c| c.expression.as_deref())
            .is_some_and(|e| referenced_identifiers(e).contains("stoich"));
        let setting = if rusefi_like {
            Some("stoichRatioPrimary")
        } else {
            divides.then_some("stoich")
        };
        let stoich = setting
            .and_then(|name| Some((name, def.constants.get(name)?)))
            .map(|(name, c)| read_constant_from_cache_or_tune(name, c, def.endianness, tune, cache))
            .filter(|v| plausible(*v));
        MixtureSource {
            declared: def
                .ve_analyze
                .as_ref()
                .map(|c| c.lambda_channel.trim().to_string())
                .filter(|c| !c.is_empty()),
            stoich,
            own_afr: !rusefi_like && leanest(target_table) >= LAMBDA_AFR_THRESHOLD,
        }
    }

    /// The AFR that is lambda 1 in `target_table` and the readings, when it
    /// isn't petrol's: it says where the sensor's limits are.
    ///
    /// Only when the targets bear the setting out. A tune with E85's ratio
    /// set may still have both its sensor and its table on petrol's scale.
    pub(crate) fn scale(&self, target_table: &[Vec<f64>]) -> Option<f64> {
        self.stoich
            .filter(|s| self.own_afr && leanest(target_table) <= s * 1.2)
    }

    /// The engine's mixture in `data`, `None` when no channel has it. A
    /// channel at 0 is one its firmware doesn't fill, so the next is asked;
    /// with all of them at 0 the sensor isn't reading, and 0 it is.
    pub(crate) fn read(&self, data: &HashMap<String, f64>) -> Option<f64> {
        let (first, then) = if self.own_afr {
            (AFR, LAMBDA)
        } else {
            (LAMBDA, AFR)
        };
        let mut readings = self
            .declared
            .iter()
            .map(String::as_str)
            .chain(first.iter().copied())
            .chain([PETROL_AFR])
            .chain(then.iter().copied())
            .filter_map(|name| Some((name, *data.get(name)?)))
            .peekable();
        let nothing = readings.peek().copied();
        let (name, value) = readings.find(|(_, v)| *v > 0.0).or(nothing)?;
        Some(self.convert(name, value, data))
    }

    /// What `channel` read, on the targets' scale.
    pub(crate) fn convert(&self, channel: &str, value: f64, data: &HashMap<String, f64>) -> f64 {
        let stoich = || {
            data.get(LIVE_STOICH)
                .copied()
                .filter(|v| plausible(*v))
                .or(self.stoich)
                .unwrap_or(STOICH_AFR)
        };
        if value < LAMBDA_AFR_THRESHOLD {
            value * if self.own_afr { stoich() } else { STOICH_AFR }
        } else if self.own_afr || !AFR.contains(&channel) {
            value
        } else {
            value * (STOICH_AFR / stoich())
        }
    }
}

/// Whether `v` is some fuel's stoichiometric ratio: methanol's is 6.4,
/// methane's 17.2.
fn plausible(v: f64) -> bool {
    (5.0..=20.0).contains(&v)
}

fn leanest(table: &[Vec<f64>]) -> f64 {
    table.iter().flatten().copied().fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::MixtureSource;
    use crate::test_fixtures::{autotune_session, parse, start_autotune_on, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::ini::OutputChannel;
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::collections::HashMap;

    const HEAD: &str = "[MegaTune]\nsignature = \"mixture test\"\n[Constants]\n\
        endianness = little\nnPages = 1\npageSize = 16\npage = 1\n";

    /// As rusEFI, FOME and epicEFI have it.
    fn rusefi_like(declared: &str) -> String {
        format!(
            "{HEAD}stoichRatioPrimary = scalar, U08, 0, \":1\", 0.1, 0, 5, 25, 1\n\
             [OutputChannels]\nochBlockSize = 16\n\
             lambdaValue = scalar, U16, 0, \"\", 0.0001, 0\n\
             AFRValue = scalar, U16, 2, \"AFR\", 0.001, 0\n\
             afrGasolineScale = scalar, U16, 4, \"AFR\", 0.001, 0\n\
             stoichiometricRatio = scalar, U16, 6, \"\", 0.001, 0\n\
             [VeAnalyze]\nveAnalyzeMap = veTableTbl, targetTbl, {declared}, ego\n"
        )
    }

    /// As Speeduino has it.
    fn speeduino_like(declared: &str) -> String {
        format!(
            "{HEAD}stoich = scalar, U08, 0, \":1\", 0.1, 0, 0, 25.5, 1\n\
             [OutputChannels]\nochBlockSize = 16\n\
             afr = scalar, U08, 0, \"O2\", 0.1, 0\n\
             lambda = {{ afr / stoich }}\n\
             [VeAnalyze]\nveAnalyzeMap = veTable1Tbl, targetTbl, {declared}, ego\n"
        )
    }

    fn source(ini: &str, setting: (&str, f64), target: f64) -> MixtureSource {
        let mut tune = TuneFile::new("mixture test");
        tune.constants
            .insert(setting.0.into(), TuneValue::Scalar(setting.1));
        MixtureSource::new(&parse(ini), None, Some(&tune), &[vec![target]])
    }

    fn read(source: &MixtureSource, data: &[(&str, f64)]) -> f64 {
        let data: HashMap<String, f64> = data.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        let afr = source.read(&data).expect("a mixture");
        (afr * 1e6).round() / 1e6
    }

    /// Lambda 0.9 on E85 reads 8.1 on the AFR channel: 13.23 on the scale of
    /// the AFR table, and of a lambda table times 14.7.
    #[tokio::test]
    async fn an_afr_of_the_fuels_own_is_held_against_petrols_scale() {
        let _symbols = INI_SYMBOLS.lock().await;
        let e85 = ("stoichRatioPrimary", 9.0);
        for (declared, target) in [("lambdaValue", 0.9), ("afrGasolineScale", 13.2)] {
            let s = source(&rusefi_like(declared), e85, target);
            let live = [
                ("lambdaValue", 0.9),
                ("AFRValue", 8.1),
                ("afr", 8.1),
                ("afrGasolineScale", 13.23),
                ("stoichiometricRatio", 9.0),
            ];
            assert_eq!(read(&s, &live), 13.23, "{declared}");
            // A log with less: the live ratio, or the setting.
            assert_eq!(
                read(&s, &[("AFRValue", 9.0), ("stoichiometricRatio", 10.0)]),
                13.23
            );
            assert_eq!(read(&s, &[("AFRValue", 8.1)]), 13.23);
            assert_eq!(s.scale(&[vec![target]]), None);
        }
        // Petrol reads as it always did, to the last digit.
        let s = source(
            &rusefi_like("lambdaValue"),
            ("stoichRatioPrimary", 14.7),
            0.9,
        );
        let data = HashMap::from([("AFRValue".to_string(), 13.1)]);
        assert_eq!(s.read(&data), Some(13.1));
    }

    /// Speeduino's AFR table is on the scale of its AFR channel: they are
    /// held against each other as they are, whatever `stoich` says.
    #[tokio::test]
    async fn speeduinos_afr_is_held_against_its_own_table() {
        let _symbols = INI_SYMBOLS.lock().await;
        let e85 = ("stoich", 9.8);
        let s = source(&speeduino_like("afr"), e85, 9.8);
        assert_eq!(read(&s, &[("afr", 8.8), ("lambda", 0.898)]), 8.8);
        assert_eq!(s.scale(&[vec![9.8]]), Some(9.8), "the sensor's limits too");
        // The ratio set for E85, sensor and table still on petrol's scale.
        assert_eq!(s.scale(&[vec![14.7]]), None);

        // Its lambda table: lambda with lambda, from the AFR if need be.
        let s = source(&speeduino_like("lambda"), e85, 0.9);
        assert_eq!(read(&s, &[("afr", 8.82), ("lambda", 0.9)]), 13.23);
        assert_eq!(read(&s, &[("afr", 8.82)]), 13.23);
    }

    /// The definition names a channel the firmware leaves at 0.
    #[tokio::test]
    async fn a_channel_at_zero_gives_way_to_one_that_reads() {
        let _symbols = INI_SYMBOLS.lock().await;
        let petrol = ("stoichRatioPrimary", 14.7);
        let s = source(&rusefi_like("afrGasolineScale"), petrol, 14.7);
        let live = [("afrGasolineScale", 0.0), ("AFRValue", 13.1)];
        assert_eq!(read(&s, &live), 13.1);
        let unplugged = [("afrGasolineScale", 0.0), ("AFRValue", 0.0)];
        assert_eq!(read(&s, &unplugged), 0.0);
    }

    /// Makes the fixture's ECU one whose AFR is the fuel's own.
    async fn on_fuels_own_afr(session: &Backend) {
        let mut def = session.definition.lock().await;
        let def = def.as_mut().unwrap();
        for name in ["AFRValue", "stoichiometricRatio"] {
            let channel = OutputChannel {
                name: name.into(),
                ..Default::default()
            };
            def.output_channels.insert(name.into(), channel);
        }
        def.output_channels.remove("afr");
        def.ve_analyze.as_mut().unwrap().lambda_channel = "lambdaValue".into();
    }

    /// E85 at lambda 1.05 against the 14.7 of the AFR table: 5 % more fuel.
    /// Read as petrol's, its 9.45 was left out or asked for far less.
    #[tokio::test]
    async fn e85_is_corrected_by_its_lambda_live_and_from_a_log() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        on_fuels_own_afr(&session).await;

        start_autotune_on(&session, "veTable1Tbl", None).await;
        let mut data: HashMap<String, f64> = [
            ("rpm", 3000.0),
            ("map", 60.0),
            ("tps", 20.0),
            ("coolant", 90.0),
            ("ve", 50.0),
            ("AFRValue", 9.45),
            ("stoichiometricRatio", 9.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        crate::realtime_stream::apply_channel_aliases(&mut data);
        for i in 0..200 {
            crate::realtime_stream::feed_autotune_data(&session, &data, 1_000 + i * 50).await;
        }
        let heat = session.get_autotune_heatmap(None).await.unwrap();
        assert_eq!(heat.len(), 1, "one cell driven");
        assert!((heat[0].recommended_value - 52.5).abs() < 0.01, "{heat:?}");
        session.stop_autotune().await.unwrap();

        let mut csv = String::from("Time,rpm,map,tps,coolant,AFRValue,stoichiometricRatio\n");
        for i in 0..200 {
            csv += &format!("{:.2},3000,60,20,90,9.45,9.0\n", f64::from(i) * 0.05);
        }
        let path = dir.path().join("e85.csv");
        std::fs::write(&path, csv).unwrap();
        let run = session
            .autotune_from_log(
                path.to_string_lossy().into_owned(),
                "veTable1Tbl".into(),
                None,
            )
            .await
            .unwrap();
        let cell = &run.results[0];
        assert!((cell.proposed_ve - 52.5).abs() < 0.01, "{cell:?}");
        assert!((cell.mean_afr - 15.435).abs() < 0.01, "{cell:?}");
        assert!((cell.target_afr - 14.7).abs() < 0.01, "{cell:?}");
    }
}
