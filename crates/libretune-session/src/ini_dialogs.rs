//! INI dialog/indicator/port-editor/help/expression query commands.

use crate::port_editor::{load_port_editor_store, save_port_editor_store, PortEditorAssignment};
use crate::string_context::{build_string_context_filtered, referenced_identifiers};
use crate::{Session, SessionResult};
use libretune_core::ini::expression::{evaluate, evaluate_display_string, Parser};
use libretune_core::ini::{DialogDefinition, HelpTopic};
use std::collections::HashMap;

impl Session {
    /// Evaluates an INI expression (visibility condition) with given context values.
    ///
    /// Used to determine if menu items, dialogs, or fields should be shown
    /// based on current constant values.
    ///
    /// # Arguments
    /// * `expression` - INI expression string (e.g., "{ nCylinders > 4 }")
    /// * `context` - HashMap of variable names to current values
    ///
    /// Returns: Boolean result of expression evaluation
    pub async fn evaluate_expression(
        &self,
        expression: String,
        context: HashMap<String, f64>,
    ) -> SessionResult<bool> {
        // Only the identifiers this expression mentions: the dashboard calls this
        // every 250 ms per conditioned gauge, and the unfiltered build clones every
        // string, array and bitfield option list in the INI (~100 ms on a real
        // Speeduino tune) to answer a question about one or two names.
        let names = referenced_identifiers(&expression);
        let string_ctx = build_string_context_filtered(self, Some(&names)).await;
        let def_guard = self.definition.lock().await;
        let mut context = context;
        if let Some(def) = def_guard.as_ref() {
            for (name, ch) in &def.output_channels {
                if ch.is_computed() {
                    context.remove(name);
                }
            }
            def.fold_computed_output_channels(&mut context);
        }
        drop(def_guard);
        let mut parser = Parser::new(&expression);
        let expr = parser.parse()?;
        let val = evaluate(&expr, &context, Some(&string_ctx))?;
        Ok(val.as_bool())
    }

    /// Evaluate a display string that may be a braced INI expression (e.g. gauge titles).
    pub async fn evaluate_string_expression(
        &self,
        expression: String,
        context: HashMap<String, f64>,
    ) -> SessionResult<String> {
        let names = referenced_identifiers(&expression);
        let string_ctx = build_string_context_filtered(self, Some(&names)).await;
        Ok(evaluate_display_string(
            &expression,
            &context,
            Some(&string_ctx),
        ))
    }

    /// Retrieves a dialog definition from the INI file.
    ///
    /// Gets the complete dialog structure including panels, fields, and layout
    /// for rendering settings dialogs.
    ///
    /// # Arguments
    /// * `name` - Dialog name from INI definition
    ///
    /// Returns: Complete DialogDefinition structure
    pub async fn get_dialog_definition(&self, name: String) -> SessionResult<DialogDefinition> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // First try a real `dialog = name` defined in the INI.
        if let Some(defn) = def.dialogs.get(&name) {
            return Ok(defn.clone());
        }

        // Then synthesize the built-in TunerStudio `std_*` panels (e.g.
        // std_injection) from the constants actually present in this INI. These
        // panels are referenced via `panel = std_injection` but never defined as
        // a dialog; without this the Engine Constants dialog renders a placeholder
        // instead of reqFuel/divider/alternate/etc. (issue #152).
        if let Some(defn) = def.std_panel_definition(&name) {
            return Ok(defn);
        }

        Err(format!("Dialog {} not found", name).into())
    }

    /// Retrieves an indicator panel definition from the INI file.
    ///
    /// # Arguments
    /// * `name` - Indicator panel name from INI definition
    ///
    /// Returns: IndicatorPanel structure with LED/indicator configurations
    pub async fn get_indicator_panel(
        &self,
        name: String,
    ) -> SessionResult<libretune_core::ini::IndicatorPanel> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def
            .indicator_panels
            .get(&name)
            .cloned()
            .ok_or_else(|| format!("IndicatorPanel {} not found", name))?)
    }

    /// Retrieves a readout panel definition from the INI file.
    pub async fn get_readout_panel(
        &self,
        name: String,
    ) -> SessionResult<libretune_core::ini::ReadoutPanel> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def
            .readout_panels
            .get(&name)
            .cloned()
            .ok_or_else(|| format!("ReadoutPanel {} not found", name))?)
    }

    /// Retrieves a port editor configuration from the INI file.
    ///
    /// # Arguments
    /// * `name` - Port editor name from INI definition
    ///
    /// Returns: PortEditorConfig for I/O pin assignment UI
    pub async fn get_port_editor(
        &self,
        name: String,
    ) -> SessionResult<libretune_core::ini::PortEditorConfig> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // First try to get from INI definition
        if let Some(config) = def.port_editors.get(&name) {
            return Ok(config.clone());
        }

        // For built-in std_port_edit, provide a default if not explicitly defined
        if name == "std_port_edit" {
            return Ok(libretune_core::ini::PortEditorConfig {
                name: "std_port_edit".to_string(),
                label: "Output Port Settings".to_string(),
                enable_condition: None,
            });
        }

        Err(format!("PortEditor {} not found", name).into())
    }

    /// Retrieves saved port editor assignments for the current project.
    pub async fn get_port_editor_assignments(
        &self,
        name: String,
    ) -> SessionResult<Vec<PortEditorAssignment>> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_ref()
            .ok_or_else(|| "No project open".to_string())?;

        let store = load_port_editor_store(project)?;
        Ok(store.assignments.get(&name).cloned().unwrap_or_default())
    }

    /// Saves port editor assignments for the current project.
    pub async fn save_port_editor_assignments(
        &self,
        name: String,
        assignments: Vec<PortEditorAssignment>,
    ) -> SessionResult<()> {
        let proj_guard = self.current_project.lock().await;
        let project = proj_guard
            .as_ref()
            .ok_or_else(|| "No project open".to_string())?;

        let mut store = load_port_editor_store(project)?;
        store.assignments.insert(name, assignments);
        Ok(save_port_editor_store(project, &store)?)
    }

    /// Retrieves a help topic from the INI file.
    ///
    /// # Arguments
    /// * `name` - Help topic name from INI definition
    ///
    /// Returns: HelpTopic with title and content
    pub async fn get_help_topic(&self, name: String) -> SessionResult<HelpTopic> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def
            .help_topics
            .get(&name)
            .cloned()
            .ok_or_else(|| format!("Help topic {} not found", name))?)
    }
}

#[cfg(test)]
mod tests {
    use crate::port_editor::PortEditorAssignment;
    use crate::test_fixtures::{parse, session_with_project, DIALOG_INI, INI_SYMBOLS, TEST_INI};
    use crate::Session;
    use std::collections::HashMap;

    async fn with_definition(ini: &str) -> Session {
        let session = Session::for_test();
        *session.definition.lock().await = Some(parse(ini));
        session
    }

    fn context(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[tokio::test]
    async fn a_condition_is_evaluated_with_computed_channels_from_the_ini() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = with_definition(DIALOG_INI).await;
        let eval = |expr: &str, ctx: HashMap<String, f64>| {
            let session = &session;
            let expr = expr.to_string();
            async move { session.evaluate_expression(expr, ctx).await }
        };
        assert!(eval("rpm > 1000", context(&[("rpm", 1500.0)]))
            .await
            .unwrap());
        assert!(!eval("rpm > 1000", context(&[("rpm", 900.0)]))
            .await
            .unwrap());
        // A computed channel is folded from the INI's formula, whatever value
        // the caller sent for it.
        assert!(eval(
            "rpmDoubled == 3000",
            context(&[("rpm", 1500.0), ("rpmDoubled", 1.0)])
        )
        .await
        .unwrap());
        assert!(eval("rpm >", HashMap::new()).await.is_err());

        // With no definition there is nothing to fold, but plain
        // conditions still evaluate.
        let bare = Session::for_test();
        assert!(bare
            .evaluate_expression("2 > 1".into(), HashMap::new())
            .await
            .unwrap());
        // A display string is evaluated only when it is a braced expression.
        let display = |raw: &str, ctx: HashMap<String, f64>| {
            let session = &session;
            let raw = raw.to_string();
            async move { session.evaluate_string_expression(raw, ctx).await.unwrap() }
        };
        assert_eq!(
            display("{ rpm * 2 }", context(&[("rpm", 21.0)])).await,
            "42"
        );
        assert_eq!(
            display("Engine speed", HashMap::new()).await,
            "Engine speed"
        );
        // One that fails to evaluate is shown as written.
        assert_eq!(display("{ rpm * }", HashMap::new()).await, "{ rpm * }");
    }

    #[tokio::test]
    async fn dialogs_panels_and_help_are_looked_up_by_name() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = with_definition(DIALOG_INI).await;

        let dialog = session
            .get_dialog_definition("engineDialog".into())
            .await
            .unwrap();
        assert_eq!(dialog.title, "Engine Constants");
        // A built-in std_* panel is synthesised from the INI's constants.
        let injection = session
            .get_dialog_definition("std_injection".into())
            .await
            .unwrap();
        assert_eq!(injection.title, "Injection Setup");
        assert_eq!(
            session
                .get_dialog_definition("nope".into())
                .await
                .unwrap_err()
                .to_string(),
            "Dialog nope not found"
        );

        let panel = session
            .get_indicator_panel("statusPanel".into())
            .await
            .unwrap();
        assert_eq!(panel.columns, 3);
        assert_eq!(panel.indicators.len(), 1);
        assert_eq!(
            session
                .get_indicator_panel("nope".into())
                .await
                .unwrap_err()
                .to_string(),
            "IndicatorPanel nope not found"
        );

        let readouts = session.get_readout_panel("livePanel".into()).await.unwrap();
        assert_eq!(readouts.columns, 2);
        assert_eq!(
            session
                .get_readout_panel("nope".into())
                .await
                .unwrap_err()
                .to_string(),
            "ReadoutPanel nope not found"
        );

        let help = session.get_help_topic("reqFuelHelp".into()).await.unwrap();
        assert_eq!(help.title, "Required Fuel");
        assert_eq!(
            help.text_lines,
            ["The injector open time for a full cycle."]
        );
        assert_eq!(help.web_url.as_deref(), Some("https://example.org/reqfuel"));
        assert_eq!(
            session
                .get_help_topic("nope".into())
                .await
                .unwrap_err()
                .to_string(),
            "Help topic nope not found"
        );

        let port = session.get_port_editor("boostOut".into()).await.unwrap();
        assert_eq!(port.label, "Boost Output");
        // The parser keeps the spaces inside the braces.
        assert_eq!(
            port.enable_condition.as_deref().map(str::trim),
            Some("nCylinders > 2")
        );
        // The standard port editor exists whether or not the INI declares it.
        let std_port = session
            .get_port_editor("std_port_edit".into())
            .await
            .unwrap();
        assert_eq!(std_port.label, "Output Port Settings");
        assert_eq!(
            session
                .get_port_editor("nope".into())
                .await
                .unwrap_err()
                .to_string(),
            "PortEditor nope not found"
        );
    }

    #[tokio::test]
    async fn every_lookup_needs_a_definition() {
        let session = Session::for_test();
        let name = || "x".to_string();
        let errors = [
            session.get_dialog_definition(name()).await.unwrap_err(),
            session.get_indicator_panel(name()).await.unwrap_err(),
            session.get_readout_panel(name()).await.unwrap_err(),
            session.get_port_editor(name()).await.unwrap_err(),
            session.get_help_topic(name()).await.unwrap_err(),
        ];
        for err in errors {
            assert_eq!(err.to_string(), "Definition not loaded");
        }
    }

    fn assignment(id: &str, pin: &str) -> PortEditorAssignment {
        PortEditorAssignment {
            id: id.into(),
            name: format!("Output {id}"),
            physical_pin: pin.into(),
            function: "boost".into(),
            channel: 1,
            inverted: false,
            pullup: true,
            description: String::new(),
        }
    }

    #[tokio::test]
    async fn port_assignments_are_kept_per_editor_in_the_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;

        assert!(session
            .get_port_editor_assignments("boostOut".into())
            .await
            .unwrap()
            .is_empty());
        session
            .save_port_editor_assignments("boostOut".into(), vec![assignment("1", "D3")])
            .await
            .unwrap();
        session
            .save_port_editor_assignments("std_port_edit".into(), vec![assignment("2", "D7")])
            .await
            .unwrap();

        let saved = session
            .get_port_editor_assignments("boostOut".into())
            .await
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].physical_pin, "D3");
        let store = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .join("projectCfg/port_editor.json");
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
        assert_eq!(json["assignments"]["std_port_edit"][0]["physicalPin"], "D7");

        // A store that is not JSON is reported, not replaced.
        std::fs::write(&store, "not json").unwrap();
        let err = session
            .get_port_editor_assignments("boostOut".into())
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("Failed to parse port editor store"),
            "{err}"
        );

        let closed = Session::for_test();
        assert_eq!(
            closed
                .get_port_editor_assignments("boostOut".into())
                .await
                .unwrap_err()
                .to_string(),
            "No project open"
        );
        assert_eq!(
            closed
                .save_port_editor_assignments("boostOut".into(), Vec::new())
                .await
                .unwrap_err()
                .to_string(),
            "No project open"
        );
    }
}
