//! What happens on Quit, Close Window or the window's close button (issue
//! #425). Edits are kept as they happen (PLAN.md, "Autosave and history"),
//! so what is asked about is work quitting would cut short (AutoTune
//! watching, a recording, a capture; a burn can't be left at all), then a
//! tune that isn't burned: the ECU loses it at the next power-off.

/// The tune's state when the user asks to leave.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TuneState {
    /// Connected to a real ECU (the demo ECU has nothing to burn to).
    pub connected: bool,
    /// Changed since the last burn.
    pub unburned: bool,
}

/// What the user picked in the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    BurnAndQuit,
    Quit,
    Stay,
}

/// The question to ask before leaving, or `None` to just go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub message: String,
    pub detail: String,
    /// Button labels, with what each one means.
    pub answers: Vec<(&'static str, Answer)>,
}

impl Question {
    pub fn labels(&self) -> Vec<&'static str> {
        self.answers.iter().map(|(label, _)| *label).collect()
    }

    /// The answer for the button at `index`; anything else stays.
    pub fn answer(&self, index: usize) -> Answer {
        self.answers.get(index).map_or(Answer::Stay, |(_, a)| *a)
    }
}

/// Only a connected ECU is asked about: the tune itself is kept in the
/// project as it changes, so offline there is nothing to lose.
pub fn question(state: TuneState) -> Option<Question> {
    if !state.unburned || !state.connected {
        return None;
    }
    Some(Question {
        message: "The ECU has changes that aren't burned".into(),
        detail: "The ECU loses changes that aren't burned when it powers off. They are \
                 kept in the project either way."
            .into(),
        answers: vec![
            ("Burn and Quit", Answer::BurnAndQuit),
            ("Quit Without Burning", Answer::Quit),
            ("Cancel", Answer::Stay),
        ],
    })
}

/// The project's last changes couldn't be written, for the reason in
/// `error`: stay, or go on without them (`without`, the button's label).
pub fn unsaved_question(error: &str, without: &'static str) -> Question {
    let error = error.trim_end().trim_end_matches('.');
    Question {
        message: "The tune couldn't be saved".into(),
        detail: format!(
            "{error}.\n\nIf you go on, what changed since the last save is lost. Stay to put \
             it right, or to save the tune somewhere else with File › Export Tune…"
        ),
        // The first is the default: Return stays.
        answers: vec![("Cancel", Answer::Stay), (without, Answer::Quit)],
    }
}

/// Work going on that leaving (or closing its tab) would cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// Writing the ECU's flash: never left half done.
    Burning,
    AutoTune,
    Recording,
    Capturing,
    Listening,
    /// The AFR delay test stepping the fuel.
    DelayTest,
}

impl Busy {
    /// What is going on, as a heading.
    pub fn what(self) -> &'static str {
        match self {
            Busy::Burning => "A burn is in progress",
            Busy::AutoTune => "AutoTune is watching the engine",
            Busy::Recording => "A log is recording",
            Busy::Capturing => "A trigger capture is running",
            Busy::Listening => "Listening on the CAN bus",
            Busy::DelayTest => "The AFR delay test is running",
        }
    }

    /// The tab badge's tooltip.
    pub fn badge(self) -> &'static str {
        match self {
            Busy::Burning => "Burning",
            Busy::AutoTune => "AutoTune is watching the engine",
            Busy::Recording => "Recording a log",
            Busy::Capturing => "Capturing",
            Busy::Listening => "Listening on the CAN bus",
            Busy::DelayTest => "Stepping the fuel",
        }
    }

    /// Whether closing its tab stops it (a recording carries on without
    /// the Log tab).
    pub fn ends_with_tab(self) -> bool {
        matches!(
            self,
            Busy::AutoTune | Busy::Capturing | Busy::Listening | Busy::DelayTest
        )
    }

    /// What stopping it now loses.
    fn loses(self) -> &'static str {
        match self {
            Busy::Burning => {
                "Wait for it to finish: a burn cut short can leave the ECU's \
                              settings half written."
            }
            Busy::AutoTune => "Its proposals you haven't reviewed are lost.",
            Busy::Recording => "The log is kept up to now.",
            Busy::Capturing => "The capture is cut short and not saved.",
            Busy::Listening => "The frames heard aren't saved.",
            Busy::DelayTest => "The step under way is put back; the tests so far are kept.",
        }
    }
}

/// Before quitting (`verb` "Quit") or closing a tab (`verb` "Close"):
/// what is running, and whether to keep it or stop it. A burn running
/// only lets you wait. `None` with nothing running.
pub fn busy_question(busy: &[Busy], verb: &str) -> Option<Question> {
    if busy.contains(&Busy::Burning) {
        return Some(Question {
            message: Busy::Burning.what().into(),
            detail: Busy::Burning.loses().into(),
            answers: vec![("OK", Answer::Stay)],
        });
    }
    let first = *busy.first()?;
    let message = if busy.len() == 1 {
        first.what().to_string()
    } else {
        "Some work is still running".to_string()
    };
    let detail = if busy.len() == 1 {
        format!("{verb} stops it. {}", first.loses())
    } else {
        let lines: Vec<String> = busy
            .iter()
            .map(|b| format!("• {}. {}", b.what(), b.loses()))
            .collect();
        format!("{verb} stops them.\n\n{}", lines.join("\n"))
    };
    Some(Question {
        message,
        detail,
        // The first is the default: Return keeps it running.
        answers: vec![
            ("Keep Running", Answer::Stay),
            (
                if verb == "Quit" {
                    "Stop and Quit"
                } else {
                    "Stop and Close"
                },
                Answer::Quit,
            ),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_asks_only_when_the_tune_is_not_burned() {
        assert_eq!(question(TuneState::default()), None);
        let connected = TuneState {
            connected: true,
            unburned: false,
        };
        assert_eq!(question(connected), None, "burned: just go");

        let q = question(TuneState {
            connected: true,
            unburned: true,
        })
        .expect("asks");
        assert_eq!(
            q.labels(),
            ["Burn and Quit", "Quit Without Burning", "Cancel"]
        );
        assert_eq!(q.answer(0), Answer::BurnAndQuit);
        assert_eq!(q.answer(1), Answer::Quit);
        assert_eq!(q.answer(2), Answer::Stay);
        assert_eq!(q.answer(9), Answer::Stay, "a dismissed prompt stays");

        let offline = question(TuneState {
            connected: false,
            unburned: true,
        });
        assert_eq!(offline, None, "kept in the project, nothing to burn to");
    }

    #[test]
    fn a_tune_that_cannot_be_saved_is_not_left_without_asking() {
        let q = unsaved_question("The disk is full.", "Quit Without Saving");
        assert!(q.detail.starts_with("The disk is full.\n"), "{}", q.detail);
        assert_eq!(q.labels(), ["Cancel", "Quit Without Saving"]);
        assert_eq!(q.answer(0), Answer::Stay, "Return stays");
        assert_eq!(q.answer(1), Answer::Quit);
        assert_eq!(q.answer(usize::MAX), Answer::Stay, "dismissed");
    }

    #[test]
    fn running_work_is_asked_about_and_a_burn_is_waited_for() {
        assert_eq!(busy_question(&[], "Quit"), None);

        let one = busy_question(&[Busy::AutoTune], "Quit").expect("asks");
        assert_eq!(one.message, "AutoTune is watching the engine");
        assert!(one.detail.starts_with("Quit stops it."), "{}", one.detail);
        assert_eq!(one.labels(), ["Keep Running", "Stop and Quit"]);
        assert_eq!(one.answer(0), Answer::Stay, "Return keeps it running");
        assert_eq!(one.answer(1), Answer::Quit);

        let two = busy_question(&[Busy::Recording, Busy::Listening], "Close").expect("asks");
        assert_eq!(two.message, "Some work is still running");
        assert!(two.detail.contains("A log is recording"));
        assert!(two.detail.contains("Listening on the CAN bus"));
        assert_eq!(two.labels(), ["Keep Running", "Stop and Close"]);

        let burn = busy_question(&[Busy::Recording, Busy::Burning], "Quit").expect("asks");
        assert_eq!(burn.message, "A burn is in progress");
        assert_eq!(burn.labels(), ["OK"], "no way to quit mid-burn");
        assert_eq!(burn.answer(0), Answer::Stay);
    }
}
