//! Base map generator command (engine-spec → starter VE/ignition/AFR maps).

use crate::{Backend, BackendResult};

impl Backend {
    /// Generate a base map from engine specifications
    /// The arguments are the frontend's named command arguments, one each.
    #[allow(clippy::too_many_arguments)]
    pub async fn generate_base_map(
        &self,
        cylinder_count: u8,
        displacement_cc: f64,
        injector_size_cc: f64,
        fuel_type: String,
        aspiration: String,
        stroke_type: String,
        injection_mode: String,
        ignition_mode: String,
        idle_rpm: u16,
        redline_rpm: u16,
        boost_target_kpa: Option<f64>,
        target_wot_afr: Option<f64>,
    ) -> BackendResult<serde_json::Value> {
        use libretune_core::basemap::{
            Aspiration, EngineSpec, FuelType, IgnitionMode, InjectionMode, StrokeType,
        };

        let fuel = match fuel_type.to_lowercase().as_str() {
            "gasoline" | "petrol" => FuelType::Gasoline,
            "e85" => FuelType::E85,
            "e100" => FuelType::E100,
            "methanol" => FuelType::Methanol,
            "lpg" | "propane" => FuelType::LPG,
            _ => return Err(format!("Unknown fuel type: {}", fuel_type).into()),
        };

        let asp = match aspiration.to_lowercase().as_str() {
            "na" | "naturally_aspirated" => Aspiration::NA,
            "turbo" | "turbocharged" => Aspiration::Turbo,
            "supercharged" => Aspiration::Supercharged,
            _ => return Err(format!("Unknown aspiration: {}", aspiration).into()),
        };

        let stroke = match stroke_type.to_lowercase().as_str() {
            "four_stroke" | "4stroke" | "4" => StrokeType::FourStroke,
            "two_stroke" | "2stroke" | "2" => StrokeType::TwoStroke,
            _ => return Err(format!("Unknown stroke type: {}", stroke_type).into()),
        };

        let inj = match injection_mode.to_lowercase().as_str() {
            "sequential" => InjectionMode::Sequential,
            "batch" => InjectionMode::Batch,
            "simultaneous" => InjectionMode::Simultaneous,
            "throttle_body" | "tbi" => InjectionMode::ThrottleBody,
            _ => return Err(format!("Unknown injection mode: {}", injection_mode).into()),
        };

        let ign = match ignition_mode.to_lowercase().as_str() {
            "wasted_spark" | "wastedspark" => IgnitionMode::WastedSpark,
            "coil_on_plug" | "cop" => IgnitionMode::CoilOnPlug,
            "distributor" => IgnitionMode::Distributor,
            _ => return Err(format!("Unknown ignition mode: {}", ignition_mode).into()),
        };

        let spec = EngineSpec {
            cylinder_count,
            displacement_cc,
            injector_size_cc,
            fuel_type: fuel,
            aspiration: asp,
            stroke_type: stroke,
            injection_mode: inj,
            ignition_mode: ign,
            idle_rpm,
            redline_rpm,
            boost_target_kpa,
            target_wot_afr,
            octane: None,
            compression_ratio: None,
            combustion_chamber: None,
        };

        let base_map = libretune_core::basemap::generator::generate_base_map(&spec);

        Ok(serde_json::to_value(&base_map)
            .map_err(|e| format!("Failed to serialize base map: {}", e))?)
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;

    async fn generate(fuel: &str, aspiration: &str, boost: Option<f64>) -> serde_json::Value {
        Backend::for_test()
            .generate_base_map(
                4,
                2000.0,
                440.0,
                fuel.into(),
                aspiration.into(),
                "four_stroke".into(),
                "sequential".into(),
                "cop".into(),
                800,
                7000,
                boost,
                None,
            )
            .await
            .unwrap()
    }

    fn numbers(value: &serde_json::Value) -> Vec<f64> {
        match value {
            serde_json::Value::Array(items) => items.iter().flat_map(numbers).collect(),
            serde_json::Value::Number(n) => vec![n.as_f64().unwrap()],
            _ => vec![],
        }
    }

    #[tokio::test]
    async fn a_base_map_covers_the_engines_rev_range_with_sane_tables() {
        let map = generate("gasoline", "na", None).await;

        let rpm = numbers(&map["rpm_bins"]);
        assert!(rpm.windows(2).all(|w| w[0] < w[1]), "{rpm:?}");
        assert!(rpm[0] <= 800.0 && *rpm.last().unwrap() >= 7000.0, "{rpm:?}");
        let load = numbers(&map["load_bins"]);
        assert!(load.windows(2).all(|w| w[0] < w[1]), "{load:?}");

        let ve = &map["ve_table"];
        assert_eq!(ve.as_array().unwrap().len(), load.len());
        assert_eq!(ve[0].as_array().unwrap().len(), rpm.len());
        assert!(numbers(ve).iter().all(|v| (10.0..=130.0).contains(v)));
        assert!(numbers(&map["ignition_table"])
            .iter()
            .all(|v| (-10.0..=50.0).contains(v)));
        assert!(numbers(&map["afr_table"])
            .iter()
            .all(|v| (10.0..=16.0).contains(v)));
    }

    #[tokio::test]
    async fn a_turbo_map_reaches_its_boost_target() {
        let map = generate("e85", "turbo", Some(200.0)).await;
        let load = numbers(&map["load_bins"]);
        assert!(*load.last().unwrap() >= 200.0, "{load:?}");
    }

    #[tokio::test]
    async fn unknown_engine_options_are_refused_by_name() {
        let cases = [
            (
                "diesel",
                "na",
                "four_stroke",
                "sequential",
                "cop",
                "fuel type",
            ),
            (
                "gasoline",
                "twincharged",
                "four_stroke",
                "sequential",
                "cop",
                "aspiration",
            ),
            (
                "gasoline",
                "na",
                "rotary",
                "sequential",
                "cop",
                "stroke type",
            ),
            ("gasoline", "na", "4", "port", "cop", "injection mode"),
            ("gasoline", "na", "4", "batch", "magneto", "ignition mode"),
        ];
        for (fuel, asp, stroke, inj, ign, what) in cases {
            let err = Backend::for_test()
                .generate_base_map(
                    4,
                    2000.0,
                    440.0,
                    fuel.into(),
                    asp.into(),
                    stroke.into(),
                    inj.into(),
                    ign.into(),
                    800,
                    7000,
                    None,
                    None,
                )
                .await
                .unwrap_err();
            assert!(err.to_string().contains(what), "{what}: {err}");
        }
    }
}
