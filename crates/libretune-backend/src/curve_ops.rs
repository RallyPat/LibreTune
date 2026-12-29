//! Curve get/update commands.

use crate::{Backend, BackendResult};
use libretune_core::ini::Constant;
use libretune_core::protocol::Connection;
use libretune_core::tune::TuneFile;
use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct CurveData {
    pub name: String,
    pub title: String,
    pub x_bins: Vec<f64>,
    pub y_bins: Vec<f64>,
    pub x_label: String,
    pub y_label: String,
    /// Display precision for the X bins, from the constant's `digits` column.
    pub x_digits: u8,
    /// Display precision for the Y bins, from the constant's `digits` column.
    pub y_digits: u8,
    /// X-axis range: (min, max, step)
    pub x_axis: Option<(f32, f32, f32)>,
    /// Y-axis range: (min, max, step)
    pub y_axis: Option<(f32, f32, f32)>,
    /// Output channel name for live cursor (e.g., "coolant")
    pub x_output_channel: Option<String>,
    /// Gauge name for live display
    pub gauge: Option<String>,
    /// Units (worked out when the INI writes them as an expression),
    /// decimals and range of the X and Y values, from their constants.
    pub x_format: crate::table_internals::ValueFormat,
    pub y_format: crate::table_internals::ValueFormat,
}
/// # Arguments
/// * `curve_name` - Curve name from INI definition
///
/// Returns: CurveData with x/y values and metadata
/// Read one constant's values from the loaded tune (offline) or the ECU.
///
/// Every failure returns an error rather than a zero. This used to
/// substitute `0.0` for an element that would not decode and return
/// `vec![0.0; element_count]` for a short page, a missing page, a constant
/// found nowhere, a zero-length read, and the no-tune-no-connection case -
/// five ways to hand `get_curve_data` a flat zero curve that looks like a
/// curve someone flattened. CurveEditor then persists whatever it was
/// shown, so a read that failed becomes a write. A zeroed cranking,
/// warm-up or dwell curve is the shape most likely to hurt if believed.
pub fn read_const_from_source(
    constant: &Constant,
    tune: Option<&TuneFile>,
    conn: &mut Option<&mut Connection>,
    endianness: libretune_core::ini::Endianness,
) -> Result<Vec<f64>, String> {
    let element_count = constant.shape.element_count();
    let element_size = constant.data_type.size_bytes();
    let length = constant.size_bytes() as u16;

    /// Decode `element_count` elements or say which one stopped us.
    fn decode_all(
        constant: &Constant,
        bytes: &[u8],
        base: usize,
        element_count: usize,
        element_size: usize,
        endianness: libretune_core::ini::Endianness,
        source: &str,
    ) -> Result<Vec<f64>, String> {
        let mut values = Vec::with_capacity(element_count);
        for i in 0..element_count {
            let elem_offset = base + i * element_size;
            let raw_val = constant
                .data_type
                .read_from_bytes(bytes, elem_offset, endianness)
                .ok_or_else(|| {
                    format!(
                        "Element {i} of {element_count} in '{}' could not be decoded from                              {source}. Re-sync and try again.",
                        constant.name
                    )
                })?;
            values.push(constant.raw_to_display(raw_val));
        }
        Ok(values)
    }

    // Offline: read from the tune file.
    if conn.is_none() {
        let tune_file = tune.ok_or_else(|| {
            format!(
                "No tune is loaded and no ECU is connected, so '{}' has no values to show.",
                constant.name
            )
        })?;

        // Named constants parsed from the msq <constant> tags win: they are
        // values that really are in the tune.
        if let Some(tune_value) = tune_file.constants.get(&constant.name) {
            use libretune_core::tune::TuneValue;
            match tune_value {
                TuneValue::Array(arr) => return Ok(arr.clone()),
                TuneValue::Scalar(v) => return Ok(vec![*v]),
                _ => {}
            }
        }

        // Otherwise fall back to raw page data at the INI's offset, for a
        // constant the msq did not name explicitly.
        let page_data = tune_file.pages.get(&constant.page).ok_or_else(|| {
            format!(
                "'{}' is not named in the tune and lives on page {}, which the tune does                      not contain.",
                constant.name, constant.page
            )
        })?;

        let offset = constant.offset as usize;
        let total_bytes = element_count * element_size;
        if offset + total_bytes > page_data.len() {
            return Err(format!(
                "'{}' needs {total_bytes} bytes at offset {offset} of page {}, which holds                      only {}. Re-sync the tune and try again.",
                constant.name,
                constant.page,
                page_data.len()
            ));
        }

        return decode_all(
            constant,
            page_data,
            offset,
            element_count,
            element_size,
            endianness,
            "the tune's page data",
        );
    }

    if length == 0 {
        return Err(format!(
            "'{}' has a zero-byte footprint, so there is nothing to read from the ECU.",
            constant.name
        ));
    }

    let conn_ptr = conn.as_mut().ok_or_else(|| {
        format!(
            "No ECU connection is available to read '{}'.",
            constant.name
        )
    })?;

    let params = libretune_core::protocol::commands::ReadMemoryParams {
        can_id: 0,
        page: constant.page,
        offset: constant.offset,
        length,
    };
    let raw_data = conn_ptr.read_memory(params).map_err(|e| e.to_string())?;

    // A short reply is the realistic way to get a partial curve off real
    // hardware, and it used to become zeros from the truncation point on.
    if raw_data.len() < element_count * element_size {
        return Err(format!(
            "The ECU returned {} bytes for '{}', which needs {}. Re-sync and try again.",
            raw_data.len(),
            constant.name,
            element_count * element_size
        ));
    }

    decode_all(
        constant,
        &raw_data,
        0,
        element_count,
        element_size,
        endianness,
        "the ECU reply",
    )
}

/// Snapshot of the definition-derived facts `write_constant_array_values`
/// needs, taken before `state.definition`'s lock is dropped (see
/// `update_curve_data`).
struct WriteContext {
    endianness: libretune_core::ini::Endianness,
}

fn write_constant_array_values(
    ctx: &WriteContext,
    constant: &libretune_core::ini::Constant,
    values: &[f64],
    cache: &mut libretune_core::tune::TuneCache,
    tune: &mut Option<libretune_core::tune::TuneFile>,
    tune_modified: &mut bool,
    ecu: Option<(&mut Connection, &mut crate::ecu_write::UnsentEdits)>,
) -> Result<(), String> {
    if values.len() != constant.shape.element_count() {
        return Err(format!(
            "Invalid data size for {}: expected {}, got {}",
            constant.name,
            constant.shape.element_count(),
            values.len()
        ));
    }

    let element_size = constant.data_type.size_bytes();
    let mut raw_data = vec![0u8; constant.size_bytes()];

    for (i, val) in values.iter().enumerate() {
        let raw_val = constant.display_to_raw(*val);
        let offset = i * element_size;
        constant
            .data_type
            .write_to_bytes(&mut raw_data, offset, raw_val, ctx.endianness);
    }

    // The tune takes the edit even when the cache has no page to put it in:
    // a tune saved by registered TS holds named values, not page images, so
    // offline its pages stay unloaded. Only writing when the cache took the
    // bytes threw such edits away while reporting success.
    let kept = match tune.as_mut() {
        Some(tune) => {
            crate::table_internals::sync_constant_into_tune(
                cache,
                tune,
                constant,
                &raw_data,
                ctx.endianness,
                0,
                libretune_core::tune::TuneValue::Array(values.to_vec()),
            );
            true
        }
        None => cache.write_bytes(constant.page, constant.offset, &raw_data),
    };
    if kept {
        *tune_modified = true;
    }

    if let Some((conn, unsent)) = ecu {
        let params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page: constant.page,
            offset: constant.offset,
            data: raw_data,
        };

        crate::ecu_write::send_edit(conn, unsent, params, false)
            .map_err(|e| crate::ecu_write::not_sent(&format!("'{}'", constant.name), &e))?;
    }

    Ok(())
}

impl Backend {
    pub async fn get_curve_data(&self, curve_name: String) -> BackendResult<CurveData> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or_else(|| {
            eprintln!(
                "[WARN] get_curve_data: Definition not loaded when looking for '{}'",
                curve_name
            );
            "Definition not loaded".to_string()
        })?;
        let endianness = def.endianness;

        // Diagnostic logging
        eprintln!(
            "[DEBUG] get_curve_data: Looking for '{}' in {} curves ({} map entries)",
            curve_name,
            def.curves.len(),
            def.curve_map_to_name.len()
        );

        let curve = def.get_curve_by_name_or_map(&curve_name).ok_or_else(|| {
            // Log available curves for debugging
            let available: Vec<_> = def.curves.keys().take(10).cloned().collect();
            eprintln!(
                "[WARN] get_curve_data: Curve '{}' not found. Available curves (first 10): {:?}",
                curve_name, available
            );
            format!(
                "Curve '{}' not found (checked {} curves, {} map entries)",
                curve_name,
                def.curves.len(),
                def.curve_map_to_name.len()
            )
        })?;

        eprintln!(
            "[DEBUG] get_curve_data: Found curve '{}' (title: {})",
            curve.name, curve.title
        );

        // Clone the constant info we need
        let x_const = def
            .constants
            .get(&curve.x_bins)
            .ok_or_else(|| format!("Constant {} not found", curve.x_bins))?
            .clone();
        let y_const = def
            .constants
            .get(&curve.y_bins)
            .ok_or_else(|| format!("Constant {} not found", curve.y_bins))?
            .clone();

        // Clone curve metadata
        let curve_name_out = curve.name.clone();
        let curve_title = curve.title.clone();
        let x_label = curve.column_labels.0.clone();
        let y_label = curve.column_labels.1.clone();
        let x_digits = x_const.digits;
        let y_digits = y_const.digits;
        let x_axis = curve.x_axis;
        let y_axis = curve.y_axis;
        let x_output_channel = curve.x_output_channel.clone();
        let gauge = curve.gauge.clone();
        let mut formats = [
            crate::table_internals::ValueFormat::of(&x_const),
            crate::table_internals::ValueFormat::of(&y_const),
        ];

        drop(def_guard);

        let names = formats
            .iter()
            .flat_map(|f| crate::string_context::referenced_identifiers(&f.units))
            .collect();
        let string_ctx =
            crate::string_context::build_string_context_filtered(self, Some(&names)).await;
        let numeric = {
            let tune = self.current_tune.lock().await;
            crate::string_context::numeric_context_from_tune(tune.as_ref())
        };
        for format in &mut formats {
            format.units = libretune_core::ini::expression::evaluate_display_string(
                &format.units,
                &numeric,
                Some(&string_ctx),
            );
        }
        let [x_format, y_format] = formats;

        // Get tune and connection
        // Lock order: connection before current_tune, matching the convention used
        // by every write path (get_constant_value, update_constant, etc.) — the
        // reverse order deadlocks against those.
        let skip_live = crate::constants_read::skip_live_ecu_read(self).await
            || self.ecu_missed(&[&x_const, &y_const]).await;
        let mut conn_guard = self.connection.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let mut conn = if skip_live { None } else { conn_guard.as_mut() };

        let x_bins = read_const_from_source(&x_const, tune_guard.as_ref(), &mut conn, endianness)?;
        let y_bins = read_const_from_source(&y_const, tune_guard.as_ref(), &mut conn, endianness)?;

        Ok(CurveData {
            name: curve_name_out,
            title: curve_title,
            x_bins,
            y_bins,
            x_label,
            y_label,
            x_digits,
            y_digits,
            x_axis,
            y_axis,
            x_output_channel,
            gauge,
            x_format,
            y_format,
        })
    }

    /// Updates curve X and/or Y bin values in the tune cache and optionally writes to ECU.
    pub async fn update_curve_data(
        &self,
        curve_name: String,
        y_values: Option<Vec<f64>>,
        x_values: Option<Vec<f64>>,
    ) -> BackendResult<()> {
        if y_values.is_none() && x_values.is_none() {
            return Err("No curve values provided".to_string().into());
        }

        // Snapshot only what we need from the definition, then drop the lock
        // before doing any ECU I/O below — holding it across a blocking
        // conn.write_memory() call starves every other command that needs the
        // definition (e.g. load_tune, table/curve reads). Matches the
        // established pattern in update_constant/update_constant_array_internal.
        let (x_ctx, x_const, y_ctx, y_const) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;

            let curve = def
                .get_curve_by_name_or_map(&curve_name)
                .ok_or_else(|| format!("Curve {} not found", curve_name))?;

            let x_const_name = curve.x_bins.clone();
            let y_const_name = curve.y_bins.clone();
            let x_const = def
                .constants
                .get(&x_const_name)
                .ok_or_else(|| {
                    format!(
                        "Constant {} not found for curve {}",
                        x_const_name, curve_name
                    )
                })?
                .clone();
            let y_const = def
                .constants
                .get(&y_const_name)
                .ok_or_else(|| {
                    format!(
                        "Constant {} not found for curve {}",
                        y_const_name, curve_name
                    )
                })?
                .clone();

            let x_ctx = WriteContext {
                endianness: def.endianness,
            };
            let y_ctx = WriteContext {
                endianness: def.endianness,
            };

            (x_ctx, x_const, y_ctx, y_const)
        };

        // Check both sizes before writing either: a valid X followed by a
        // wrong-sized Y used to leave the bins written (to the ECU too, when
        // connected) behind the error.
        for (values, constant) in [(&x_values, &x_const), (&y_values, &y_const)] {
            if let Some(values) = values {
                if values.len() != constant.shape.element_count() {
                    return Err(format!(
                        "Invalid data size for {}: expected {}, got {}",
                        constant.name,
                        constant.shape.element_count(),
                        values.len()
                    )
                    .into());
                }
            }
        }

        let mut conn_guard = self.connection.lock().await;
        let mut cache_guard = self.tune_cache.lock().await;
        let mut tune_guard = self.current_tune.lock().await;
        let mut modified_guard = self.tune_modified.lock().await;

        let cache = cache_guard
            .as_mut()
            .ok_or("Tune cache not initialized — open or create a project first")?;
        let mut unsent = self.ecu_unsent.lock().await;

        // Both axes, also when the ECU doesn't take the first: the app keeps
        // the whole edit and sends it again later.
        let mut written = Ok(());
        if let Some(values) = x_values {
            written = written.and(write_constant_array_values(
                &x_ctx,
                &x_const,
                &values,
                cache,
                &mut tune_guard,
                &mut modified_guard,
                conn_guard.as_mut().map(|c| (c, &mut *unsent)),
            ));
        }

        if let Some(values) = y_values {
            written = written.and(write_constant_array_values(
                &y_ctx,
                &y_const,
                &values,
                cache,
                &mut tune_guard,
                &mut modified_guard,
                conn_guard.as_mut().map(|c| (c, &mut *unsent)),
            ));
        }

        match written {
            // The second may have taken the first with it.
            Err(e) if !(crate::ecu_write::kept(&e) && unsent.is_empty()) => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod read_const_from_source_tests {
    use super::*;
    use libretune_core::ini::{DataType, Endianness, Shape};
    use libretune_core::tune::{TuneFile, TuneValue};

    /// A 4-element U08 curve at offset 2 of page 3.
    fn constant() -> Constant {
        Constant {
            name: "wueCurve".to_string(),
            page: 3,
            offset: 2,
            data_type: DataType::U08,
            scale: 1.0,
            translate: 0.0,
            shape: Shape::Array1D(4),
            ..Default::default()
        }
    }

    fn tune_with_page(bytes: Vec<u8>) -> TuneFile {
        let mut t = TuneFile::default();
        t.pages.insert(3, bytes);
        t
    }

    /// Offline reads take no connection, which is where four of the five
    /// fabrication paths lived.
    fn offline(tune: Option<&TuneFile>) -> Result<Vec<f64>, String> {
        let mut none: Option<&mut Connection> = None;
        read_const_from_source(&constant(), tune, &mut none, Endianness::Big)
    }

    #[test]
    fn a_complete_page_reads_the_real_values() {
        let t = tune_with_page(vec![0, 0, 10, 20, 30, 40]);
        assert_eq!(offline(Some(&t)).unwrap(), vec![10.0, 20.0, 30.0, 40.0]);
    }

    /// The bug: each of these returned a flat zero curve that CurveEditor
    /// showed as real and would persist on the next save.
    #[test]
    fn every_unreadable_case_refuses_instead_of_returning_zeros() {
        // Page present but too short for the curve.
        let short = tune_with_page(vec![0, 0, 10, 20]);
        let e = offline(Some(&short)).expect_err("short page must not answer");
        assert!(e.contains("wueCurve") && e.contains("page 3"), "{e}");

        // Tune loaded, but not the page this curve lives on.
        let mut elsewhere = TuneFile::default();
        elsewhere.pages.insert(9, vec![0; 64]);
        let e = offline(Some(&elsewhere)).expect_err("missing page must not answer");
        assert!(e.contains("page 3"), "{e}");

        // Neither a tune nor a connection.
        let e = offline(None).expect_err("nothing loaded must not answer");
        assert!(e.contains("wueCurve"), "{e}");
    }

    /// Values that really are in the tune still come from there - that path
    /// never fabricated anything and is deliberately unchanged.
    #[test]
    fn a_named_constant_is_served_from_the_tune() {
        let mut t = tune_with_page(vec![0, 0, 10, 20, 30, 40]);
        t.constants.insert(
            "wueCurve".to_string(),
            TuneValue::Array(vec![1.0, 2.0, 3.0, 4.0]),
        );
        assert_eq!(offline(Some(&t)).unwrap(), vec![1.0, 2.0, 3.0, 4.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini_meta::tests::{session_with, META_INI};
    use crate::table_internals::table_tests::connect_with_ecu_page;
    use crate::test_fixtures::{ecu_page, INI_SYMBOLS};
    use libretune_core::tune::{TuneCache, TuneValue};

    /// `crankCurve` in [`META_INI`]: coolant bins at 32 (raw − 40 °C) and
    /// enrichment values at 36, as both the cache's and the tune's page.
    fn curve_image() -> Vec<u8> {
        let mut page = vec![0u8; 64];
        page[32..36].copy_from_slice(&[40, 60, 80, 120]);
        page[36..40].copy_from_slice(&[150, 130, 110, 100]);
        page
    }

    /// The caller holds [`INI_SYMBOLS`].
    async fn curve_session() -> Backend {
        let session = session_with(META_INI).await;
        let def = session.definition.lock().await.clone().unwrap();
        let mut cache = TuneCache::from_definition(&def);
        cache.load_page(0, curve_image());
        let mut tune = TuneFile::new(def.signature.clone());
        tune.pages.insert(0, curve_image());
        *session.tune_cache.lock().await = Some(cache);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    async fn cache_bytes(session: &Backend, offset: u16) -> Vec<u8> {
        let cache = session.tune_cache.lock().await;
        cache
            .as_ref()
            .unwrap()
            .read_bytes(0, offset, 4)
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn a_curve_reads_its_bins_in_display_units() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        let curve = session.get_curve_data("crankCurve".into()).await.unwrap();
        assert_eq!(curve.name, "crankCurve");
        assert_eq!(curve.title, "Cranking Enrichment");
        assert_eq!(curve.x_bins, [0.0, 20.0, 40.0, 80.0]);
        assert_eq!(curve.y_bins, [150.0, 130.0, 110.0, 100.0]);
    }

    #[tokio::test]
    async fn an_unknown_curve_or_no_definition_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;
        let err = session.get_curve_data("nope".into()).await.err().unwrap();
        assert!(err.to_string().contains("'nope' not found"), "{err}");

        let empty = Backend::for_test();
        let err = empty
            .get_curve_data("crankCurve".into())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Definition not loaded"), "{err}");
    }

    #[tokio::test]
    async fn an_edit_reaches_the_cache_the_tune_and_the_modified_flag() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![160.0, 140.0, 120.0, 100.0]),
                Some(vec![-10.0, 10.0, 30.0, 70.0]),
            )
            .await
            .unwrap();

        // Display to raw: bins add the 40 °C offset back.
        assert_eq!(cache_bytes(&session, 32).await, [30, 50, 70, 110]);
        assert_eq!(cache_bytes(&session, 36).await, [160, 140, 120, 100]);
        {
            let tune = session.current_tune.lock().await;
            let tune = tune.as_ref().unwrap();
            assert!(matches!(
                tune.constants.get("crankVals"),
                Some(TuneValue::Array(v)) if v == &[160.0, 140.0, 120.0, 100.0]
            ));
            assert_eq!(
                &tune.pages[&0][32..40],
                &[30, 50, 70, 110, 160, 140, 120, 100]
            );
        }
        assert!(*session.tune_modified.lock().await);
        let curve = session.get_curve_data("crankCurve".into()).await.unwrap();
        assert_eq!(curve.x_bins, [-10.0, 10.0, 30.0, 70.0]);
    }

    /// A tune saved by registered TS holds named values and no page images,
    /// so offline the cache has no page to write to. The edit still has to
    /// reach the tune: it used to be dropped while the write reported success.
    #[tokio::test]
    async fn an_edit_to_a_tune_without_page_images_is_kept() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        let def = session.definition.lock().await.clone().unwrap();
        let mut tune = TuneFile::new(def.signature.clone());
        tune.constants.insert(
            "crankBins".into(),
            TuneValue::Array(vec![0.0, 20.0, 40.0, 80.0]),
        );
        tune.constants.insert(
            "crankVals".into(),
            TuneValue::Array(vec![150.0, 130.0, 110.0, 100.0]),
        );
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.current_tune.lock().await = Some(tune);

        session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![160.0, 140.0, 120.0, 100.0]),
                None,
            )
            .await
            .unwrap();

        let curve = session.get_curve_data("crankCurve".into()).await.unwrap();
        assert_eq!(curve.y_bins, [160.0, 140.0, 120.0, 100.0]);
        assert_eq!(curve.x_bins, [0.0, 20.0, 40.0, 80.0]);
        assert!(*session.tune_modified.lock().await);
        let tune = session.current_tune.lock().await;
        assert_eq!(
            tune.as_ref().unwrap().constant_pages.get("crankVals"),
            Some(&0)
        );
    }

    /// With no tune open the cache is the only copy, and it takes the edit.
    #[tokio::test]
    async fn an_edit_with_no_tune_open_reaches_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;
        *session.current_tune.lock().await = None;

        session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![160.0, 140.0, 120.0, 100.0]),
                None,
            )
            .await
            .unwrap();

        assert_eq!(cache_bytes(&session, 36).await, [160, 140, 120, 100]);
        assert!(*session.tune_modified.lock().await);
    }

    /// #413: the tune kept the values as entered, not as the ECU stores them.
    #[tokio::test]
    async fn an_edit_that_rounds_is_kept_as_the_ecu_stores_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![160.4, 139.6, 120.0, 100.0]),
                None,
            )
            .await
            .unwrap();

        assert_eq!(cache_bytes(&session, 36).await, [160, 140, 120, 100]);
        let tune = session.current_tune.lock().await;
        assert!(matches!(
            tune.as_ref().unwrap().constants.get("crankVals"),
            Some(TuneValue::Array(v)) if v == &[160.0, 140.0, 120.0, 100.0]
        ));
        drop(tune);
        let curve = session.get_curve_data("crankCurve".into()).await.unwrap();
        assert_eq!(curve.y_bins, [160.0, 140.0, 120.0, 100.0]);
    }

    #[tokio::test]
    async fn only_the_values_given_are_written() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        session
            .update_curve_data("crankCurve".into(), Some(vec![1.0, 2.0, 3.0, 4.0]), None)
            .await
            .unwrap();

        assert_eq!(cache_bytes(&session, 32).await, [40, 60, 80, 120]);
        assert_eq!(cache_bytes(&session, 36).await, [1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn a_wrong_sized_edit_changes_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        let err = session
            .update_curve_data("crankCurve".into(), Some(vec![1.0, 2.0, 3.0]), None)
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("expected 4, got 3"), "{err}");
        assert_eq!(cache_bytes(&session, 36).await, [150, 130, 110, 100]);
        assert!(!*session.tune_modified.lock().await);
    }

    /// Both arrays are checked before either is written: a valid X with a
    /// wrong-sized Y must not leave the bins edited behind the error.
    #[tokio::test]
    async fn a_wrong_sized_y_does_not_leave_x_written() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;

        let result = session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![1.0, 2.0]),
                Some(vec![-10.0, 10.0, 30.0, 70.0]),
            )
            .await;

        assert!(result.is_err());
        assert_eq!(cache_bytes(&session, 32).await, [40, 60, 80, 120]);
        assert!(!*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn an_edit_needs_values_a_known_curve_and_a_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = curve_session().await;
        let err = session
            .update_curve_data("crankCurve".into(), None, None)
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("No curve values"), "{err}");
        let err = session
            .update_curve_data("nope".into(), Some(vec![1.0; 4]), None)
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Curve nope not found"), "{err}");

        let no_cache = session_with(META_INI).await;
        let err = no_cache
            .update_curve_data("crankCurve".into(), Some(vec![1.0; 4]), None)
            .await
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("Tune cache not initialized"),
            "{err}"
        );
    }

    /// The ECU's page: coolant bins 30, 50, 70, 100 (raw - 40 °C) and
    /// enrichment 160, 140, 120, 105, unlike [`curve_image`].
    fn ecu_curve_image() -> Vec<u8> {
        let mut page = vec![0u8; 64];
        page[32..36].copy_from_slice(&[70, 90, 110, 140]);
        page[36..40].copy_from_slice(&[160, 140, 120, 105]);
        page
    }

    #[tokio::test]
    async fn a_connected_curve_reads_from_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) =
            connect_with_ecu_page(curve_session().await, &ecu_curve_image()).await;

        let curve = session.get_curve_data("crankCurve".into()).await.unwrap();

        assert_eq!(curve.x_bins, [30.0, 50.0, 70.0, 100.0]);
        assert_eq!(curve.y_bins, [160.0, 140.0, 120.0, 105.0]);
    }

    /// A read that fails must not become a flat zero curve: the editor would
    /// show it and then save it.
    #[tokio::test]
    async fn a_failed_ecu_read_is_an_error_not_a_flat_curve() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) = connect_with_ecu_page(curve_session().await, &ecu_curve_image()).await;
        ecu.set_link_dropped(true);

        assert!(session.get_curve_data("crankCurve".into()).await.is_err());
    }

    #[tokio::test]
    async fn a_connected_curve_edit_reaches_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _ecu) = connect_with_ecu_page(curve_session().await, &curve_image()).await;

        session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![170.0, 150.0, 125.0, 101.0]),
                Some(vec![-10.0, 10.0, 30.0, 60.0]),
            )
            .await
            .unwrap();

        let mut expected = curve_image();
        expected[32..36].copy_from_slice(&[30, 50, 70, 100]);
        expected[36..40].copy_from_slice(&[170, 150, 125, 101]);
        assert_eq!(ecu_page(&session, 0).await, expected);
        assert_eq!(cache_bytes(&session, 32).await, &expected[32..36]);
        assert_eq!(cache_bytes(&session, 36).await, &expected[36..40]);
    }

    #[tokio::test]
    async fn a_connected_curve_edit_that_cannot_reach_the_ecu_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, ecu) = connect_with_ecu_page(curve_session().await, &curve_image()).await;
        ecu.set_link_dropped(true);

        let err = session
            .update_curve_data(
                "crankCurve".into(),
                Some(vec![170.0, 150.0, 125.0, 101.0]),
                None,
            )
            .await
            .unwrap_err()
            .to_string();

        assert!(err.starts_with("'crankVals' didn't reach the ECU"), "{err}");
        assert_eq!(cache_bytes(&session, 36).await, [170, 150, 125, 101]);
        ecu.set_link_dropped(false);
        assert_eq!(
            ecu_page(&session, 0).await,
            curve_image(),
            "the ECU is untouched"
        );
    }
}
