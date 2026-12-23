//! User-defined math channels.
//!
//! Math channels evaluate runtime expressions over output channels and
//! constants, exposing the result as a virtual channel for gauges and logs.

use crate::{Backend, BackendResult};
use libretune_core::project::{save_math_channels, UserMathChannel};

/// Result of checking an expression against the loaded INI and the existing
/// math channels.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MathExpressionCheck {
    /// True when the expression parsed. `unknown_variables` is only
    /// meaningful when this is true.
    pub syntax_ok: bool,
    /// The parser error when `syntax_ok` is false; otherwise a short
    /// "valid" message for display.
    pub message: String,
    /// Variables that resolve to no INI output channel, constant, or defined
    /// math channel. Reported as a warning, not an error: a misspelled
    /// channel parses fine and then silently reads 0 at runtime, which is the
    /// most common authoring mistake and the hardest to notice.
    pub unknown_variables: Vec<String>,
}

/// A live evaluation of an expression against the current realtime snapshot.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MathExpressionPreview {
    /// The evaluated value. `None` when there is no snapshot to evaluate
    /// against (no ECU connected).
    pub value: Option<f64>,
    /// The inputs the expression used, each `None` when that channel had no
    /// value in the snapshot (and so read as 0).
    pub inputs: Vec<(String, Option<f64>)>,
    /// Why no value could be produced, when `value` is `None`.
    pub note: Option<String>,
}

/// Why `name` can't name a math channel, if it can't: formulas read it as
/// a variable, so it must be one word of letters, digits and `_`, not
/// starting with a digit.
pub fn math_channel_name_problem(name: &str) -> Option<&'static str> {
    let mut chars = name.chars();
    match chars.next() {
        None => Some("Give it a name."),
        Some(c) if !(c.is_ascii_alphabetic() || c == '_') => {
            Some("A name starts with a letter or _.")
        }
        _ if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') => {
            Some("A name is one word: letters, digits and _ only, so formulas can use it.")
        }
        _ => None,
    }
}

impl Backend {
    /// Write the channels to the project's `math_channels.json` (none
    /// without a project: they live in the backend only).
    async fn persist_math_channels(&self, channels: &[UserMathChannel]) -> BackendResult<()> {
        let project = self.current_project.lock().await;
        if let Some(ref proj) = *project {
            save_math_channels(&proj.path.join("math_channels.json"), channels)?;
        }
        Ok(())
    }

    /// Save a channel from the editor: new, or in place of `previous`
    /// (renamed or not), keeping its place in the list.
    pub async fn save_math_channel(
        &self,
        previous: Option<String>,
        mut channel: UserMathChannel,
    ) -> BackendResult<()> {
        channel.name = channel.name.trim().to_string();
        if let Some(why) = math_channel_name_problem(&channel.name) {
            return Err(why.to_string().into());
        }
        channel
            .compile()
            .map_err(|e| format!("The formula doesn't read: {e}"))?;
        let clash = {
            let def = self.definition.lock().await;
            def.as_ref()
                .is_some_and(|d| d.output_channels.contains_key(&channel.name))
        };
        if clash {
            return Err(format!(
                "The ECU already has a channel called {}: pick another name.",
                channel.name
            )
            .into());
        }
        let mut channels = self.math_channels.lock().await;
        if channels
            .iter()
            .any(|c| c.name == channel.name && Some(&c.name) != previous.as_ref())
        {
            return Err(format!("There's already a math channel called {}.", channel.name).into());
        }
        match previous
            .as_ref()
            .and_then(|p| channels.iter().position(|c| &c.name == p))
        {
            Some(i) => channels[i] = channel,
            None => channels.push(channel),
        }
        self.persist_math_channels(&channels).await
    }

    /// Where a channel is used: other math channels' formulas and the
    /// dashboards' gauges and lights ("Math channel · Boost", "Dashboard ·
    /// Tuning").
    pub async fn math_channel_uses(&self, name: String) -> BackendResult<Vec<String>> {
        let mut uses = Vec::new();
        for c in self.math_channels.lock().await.iter() {
            if c.name != name
                && libretune_core::project::formula_names(&c.expression)
                    .iter()
                    .any(|(_, n)| *n == name)
            {
                uses.push(format!("Math channel · {}", c.name));
            }
        }
        if let Ok(dashes) = self.list_available_dashes().await {
            for dash in dashes {
                let Ok(file) = self.get_dash_file(dash.path.clone()).await else {
                    continue;
                };
                let shows = file
                    .clusters()
                    .flat_map(|c| c.components.iter())
                    .any(|c| match c {
                        libretune_core::dash::DashComponent::Gauge(g) => g.output_channel == name,
                        libretune_core::dash::DashComponent::Indicator(i) => {
                            i.output_channel == name
                        }
                    });
                if shows {
                    uses.push(format!("Dashboard · {}", dash.name));
                }
            }
        }
        Ok(uses)
    }

    /// Write every channel to `path` as JSON, to share or keep.
    pub async fn export_math_channels(&self, path: std::path::PathBuf) -> BackendResult<usize> {
        let channels = self.math_channels.lock().await;
        save_math_channels(&path, &channels)?;
        Ok(channels.len())
    }

    /// Read channels from a JSON file another project exported: each one
    /// whose formula reads is added, or replaces the one of its name.
    /// Returns how many came in and the names that didn't.
    pub async fn import_math_channels(
        &self,
        path: std::path::PathBuf,
    ) -> BackendResult<(usize, Vec<String>)> {
        let incoming = libretune_core::project::load_math_channels(&path)
            .map_err(|e| format!("That file isn't a math channels file: {e}"))?;
        let mut channels = self.math_channels.lock().await;
        let (mut taken, mut refused) = (0, Vec::new());
        for mut c in incoming {
            if math_channel_name_problem(&c.name).is_some() || c.compile().is_err() {
                refused.push(c.name);
                continue;
            }
            match channels.iter().position(|x| x.name == c.name) {
                Some(i) => channels[i] = c,
                None => channels.push(c),
            }
            taken += 1;
        }
        self.persist_math_channels(&channels).await?;
        Ok((taken, refused))
    }

    pub async fn get_math_channels(&self) -> BackendResult<Vec<UserMathChannel>> {
        Ok(self.math_channels.lock().await.clone())
    }

    pub async fn set_math_channel(&self, mut channel: UserMathChannel) -> BackendResult<()> {
        channel
            .compile()
            .map_err(|e| format!("Invalid expression: {}", e))?;

        let mut channels = self.math_channels.lock().await;

        if let Some(existing) = channels.iter_mut().find(|c| c.name == channel.name) {
            *existing = channel;
        } else {
            channels.push(channel);
        }

        let project = self.current_project.lock().await;
        if let Some(ref proj) = *project {
            let path = proj.path.join("math_channels.json");
            save_math_channels(&path, &channels)?;
        }

        Ok(())
    }

    pub async fn delete_math_channel(&self, name: String) -> BackendResult<()> {
        let mut channels = self.math_channels.lock().await;
        let initial_len = channels.len();
        channels.retain(|c| c.name != name);

        if channels.len() == initial_len {
            return Err(format!("Channel '{}' not found", name).into());
        }

        let project = self.current_project.lock().await;
        if let Some(ref proj) = *project {
            let path = proj.path.join("math_channels.json");
            save_math_channels(&path, &channels)?;
        }

        Ok(())
    }

    pub async fn validate_math_expression(&self, expr: String) -> BackendResult<String> {
        let mut parser = libretune_core::ini::expression::Parser::new(&expr);
        match parser.parse() {
            Ok(_) => Ok("Valid expression".to_string()),
            Err(e) => Err(e.into()),
        }
    }

    /// Validate an expression AND resolve its variables against the loaded INI's
    /// output channels, constants, and the already-defined math channels.
    ///
    /// Pure syntax validation ([`validate_math_expression`]) cannot catch a
    /// misspelled channel name; this can.
    pub async fn check_math_expression(&self, expr: String) -> BackendResult<MathExpressionCheck> {
        let ast = {
            let mut parser = libretune_core::ini::expression::Parser::new(&expr);
            match parser.parse() {
                Ok(ast) => ast,
                Err(e) => {
                    return Ok(MathExpressionCheck {
                        syntax_ok: false,
                        message: e,
                        // Explicitly empty AND flagged via syntax_ok: a caller
                        // must not read this as "all variables are known".
                        unknown_variables: Vec::new(),
                    });
                }
            }
        };

        let mut vars = std::collections::HashSet::new();
        libretune_core::project::collect_expression_variables(&ast, &mut vars);

        // No built-in variable names: the evaluator's time source is the
        // function timeNow(), and a function name is not a variable.
        let mut known: std::collections::HashSet<String> = std::collections::HashSet::new();
        {
            let def_guard = self.definition.lock().await;
            let math_guard = self.math_channels.lock().await;
            if let Some(def) = def_guard.as_ref() {
                known.extend(def.output_channels.keys().cloned());
                known.extend(def.constants.keys().cloned());
            }
            known.extend(math_guard.iter().map(|c| c.name.clone()));
        }

        let mut unknown: Vec<String> = vars.difference(&known).cloned().collect();
        unknown.sort();

        Ok(MathExpressionCheck {
            syntax_ok: true,
            message: "Valid expression".to_string(),
            unknown_variables: unknown,
        })
    }

    /// Evaluate an expression against the current realtime snapshot, for live
    /// preview in the editor.
    ///
    /// Missing channels read as 0, the same rule the realtime evaluator applies,
    /// so the preview shows what a gauge would. They are reported in `inputs` as
    /// `None` so the UI can flag that the number is built on absent data.
    pub async fn preview_math_expression(
        &self,
        expr: String,
    ) -> BackendResult<MathExpressionPreview> {
        let ast = libretune_core::ini::expression::Parser::new(&expr).parse()?;

        let mut vars = std::collections::HashSet::new();
        libretune_core::project::collect_expression_variables(&ast, &mut vars);

        let snapshot = match self.get_realtime_data().await {
            Ok(s) => s,
            // Not connected is a normal state for the editor, not a failure.
            Err(e) => {
                return Ok(MathExpressionPreview {
                    value: None,
                    inputs: vars.into_iter().map(|v| (v, None)).collect(),
                    note: Some(e.to_string()),
                })
            }
        };

        let context: std::collections::HashMap<String, f64> =
            snapshot.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let value = libretune_core::ini::expression::evaluate_simple(&ast, &context)?.as_f64();

        let mut inputs: Vec<(String, Option<f64>)> = vars
            .into_iter()
            .map(|v| {
                let val = context.get(&v).copied();
                (v, val)
            })
            .collect();
        inputs.sort_by(|a, b| a.0.cmp(&b.0));

        Ok(MathExpressionPreview {
            value: Some(value),
            inputs,
            note: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{
        connect_simulator, parse, session_with_project, stream_session, DIALOG_INI, INI_SYMBOLS,
        TEST_INI,
    };
    use crate::Backend;
    use libretune_core::project::{load_math_channels, UserMathChannel};

    fn channel(name: &str, expression: &str) -> UserMathChannel {
        UserMathChannel::new(name.into(), "x".into(), expression.into())
    }

    #[tokio::test]
    async fn math_channels_are_added_replaced_and_deleted_and_saved_with_the_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let file = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .join("math_channels.json");

        session
            .set_math_channel(channel("a", "1 + 1"))
            .await
            .unwrap();
        session
            .set_math_channel(channel("b", "2 * 3"))
            .await
            .unwrap();
        session
            .set_math_channel(channel("a", "4 - 1"))
            .await
            .unwrap();
        let saved: Vec<_> = load_math_channels(&file)
            .unwrap()
            .into_iter()
            .map(|c| (c.name, c.expression))
            .collect();
        assert_eq!(
            saved,
            [("a".into(), "4 - 1".into()), ("b".into(), "2 * 3".into())]
        );

        let err = session
            .set_math_channel(channel("c", "1 +"))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("Invalid expression: "), "{err}");
        assert_eq!(session.get_math_channels().await.unwrap().len(), 2);

        session.delete_math_channel("a".into()).await.unwrap();
        assert_eq!(load_math_channels(&file).unwrap().len(), 1);
        assert_eq!(
            session
                .delete_math_channel("a".into())
                .await
                .unwrap_err()
                .to_string(),
            "Channel 'a' not found"
        );

        // With no project they live in the backend only.
        let bare = Backend::for_test();
        bare.set_math_channel(channel("a", "1")).await.unwrap();
        bare.delete_math_channel("a".into()).await.unwrap();
        assert!(bare.get_math_channels().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_expression_is_checked_for_syntax_and_names_the_ini_does_not_have() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        assert_eq!(
            session
                .validate_math_expression("rpm / 2".into())
                .await
                .unwrap(),
            "Valid expression"
        );
        assert!(session
            .validate_math_expression("rpm /".into())
            .await
            .is_err());

        let check = session.check_math_expression("rpm /".into()).await.unwrap();
        assert!(!check.syntax_ok);
        assert!(check.unknown_variables.is_empty());

        *session.definition.lock().await = Some(parse(DIALOG_INI));
        session
            .math_channels
            .lock()
            .await
            .push(channel("boostPsi", "map / 6.895"));
        let check = session
            .check_math_expression("rpm + reqFuel + boostPsi + egt2 + egt1".into())
            .await
            .unwrap();
        assert!(check.syntax_ok);
        assert_eq!(check.message, "Valid expression");
        // Output channels, constants and math channels are all known.
        assert_eq!(check.unknown_variables, ["egt1", "egt2"]);
    }

    #[tokio::test]
    async fn a_preview_evaluates_against_the_ecu_s_current_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = stream_session().await;

        let offline = session
            .preview_math_expression("rpm / 2".into())
            .await
            .unwrap();
        assert_eq!(offline.value, None);
        assert_eq!(offline.inputs, [("rpm".to_string(), None)]);
        assert!(offline.note.is_some());
        assert!(session
            .preview_math_expression("rpm /".into())
            .await
            .is_err());

        let _simulator = connect_simulator(&session).await;
        let preview = session
            .preview_math_expression("map + rpm * 0 + noSuchChannel".into())
            .await
            .unwrap();
        let map = preview.inputs[0].1.unwrap();
        assert_eq!(preview.inputs[0].0, "map");
        assert_eq!(preview.inputs[1], ("noSuchChannel".to_string(), None));
        // The simulated engine is running, so rpm is fed in, though its
        // value moves from one read to the next.
        assert_eq!(preview.inputs[2].0, "rpm");
        assert!(preview.inputs[2].1.is_some());
        assert_eq!(preview.value, Some(map), "a missing name counts as 0");
        assert_eq!(preview.note, None);
        session.disconnect_ecu().await.unwrap();
    }

    #[tokio::test]
    async fn the_editor_saves_renames_in_place_and_refuses_bad_names() {
        let session = Backend::for_test();
        session
            .save_math_channel(None, channel("boost", "map - 100"))
            .await
            .unwrap();
        session
            .save_math_channel(None, channel("lambdaErr", "afr / 14.7 - 1"))
            .await
            .unwrap();
        // Renamed: same place in the list.
        session
            .save_math_channel(Some("boost".into()), channel("boostKpa", "map - 101"))
            .await
            .unwrap();
        let names: Vec<_> = session
            .get_math_channels()
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["boostKpa", "lambdaErr"]);
        for (name, why) in [
            ("", "Give it a name."),
            ("2x", "A name starts with a letter or _."),
            ("lambda err", "A name is one word"),
        ] {
            let err = session
                .save_math_channel(None, channel(name, "1"))
                .await
                .unwrap_err()
                .to_string();
            assert!(err.starts_with(why), "{name}: {err}");
        }
        let err = session
            .save_math_channel(Some("boostKpa".into()), channel("lambdaErr", "1"))
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("already a math channel"), "{err}");
    }

    #[tokio::test]
    async fn uses_name_the_formulas_that_read_a_channel() {
        let session = Backend::for_test();
        for (n, e) in [
            ("a", "rpm / 2"),
            ("b", "a * 3 + max(a, 1)"),
            ("c", "ab + 1"),
        ] {
            session
                .save_math_channel(None, channel(n, e))
                .await
                .unwrap();
        }
        let uses = session.math_channel_uses("a".into()).await.unwrap();
        assert!(uses.contains(&"Math channel · b".to_string()), "{uses:?}");
        assert!(!uses.iter().any(|u| u.ends_with("· c")), "{uses:?}");
    }

    #[tokio::test]
    async fn channels_go_out_to_a_file_and_come_back_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shared.json");
        let from = Backend::for_test();
        from.save_math_channel(None, channel("a", "rpm / 2"))
            .await
            .unwrap();
        assert_eq!(from.export_math_channels(file.clone()).await.unwrap(), 1);
        let to = Backend::for_test();
        to.save_math_channel(None, channel("a", "1")).await.unwrap();
        assert_eq!(
            to.import_math_channels(file.clone()).await.unwrap(),
            (1, vec![])
        );
        assert_eq!(
            to.get_math_channels().await.unwrap()[0].expression,
            "rpm / 2"
        );
        std::fs::write(&file, "not json").unwrap();
        assert!(to.import_math_channels(file).await.is_err());
    }
}
