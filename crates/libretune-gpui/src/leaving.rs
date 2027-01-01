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

/// Before quitting (`verb` "Quit") or closing the project (`verb` "Close").
/// Only a connected ECU is asked about: the tune itself is kept in the
/// project as it changes, so offline there is nothing to lose.
pub fn question(state: TuneState, verb: &str) -> Option<Question> {
    if !state.unburned || !state.connected {
        return None;
    }
    Some(Question {
        message: "The ECU has changes that aren't burned".into(),
        detail: "The ECU loses changes that aren't burned when it powers off. They are \
                 kept in the project either way."
            .into(),
        answers: if verb == "Quit" {
            vec![
                ("Burn and Quit", Answer::BurnAndQuit),
                ("Quit Without Burning", Answer::Quit),
                ("Cancel", Answer::Stay),
            ]
        } else {
            vec![
                ("Burn and Close", Answer::BurnAndQuit),
                ("Close Without Burning", Answer::Quit),
                ("Cancel", Answer::Stay),
            ]
        },
    })
}

/// Work going on that leaving (or closing its tab) would cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// Writing the ECU's flash: never left half done.
    Burning,
    /// Writing new firmware: neither is that.
    Flashing,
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
            Busy::Flashing => "Firmware is being written",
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
            Busy::Flashing => "Writing firmware",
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
            Busy::Flashing | Busy::AutoTune | Busy::Capturing | Busy::Listening | Busy::DelayTest
        )
    }

    /// What stopping it now loses.
    fn loses(self) -> &'static str {
        match self {
            Busy::Burning => {
                "Wait for it to finish: a burn cut short can leave the ECU's \
                              settings half written."
            }
            Busy::Flashing => "Wait for it to finish: an ECU with half its firmware doesn't start.",
            Busy::AutoTune => "Its proposals you haven't reviewed are lost.",
            Busy::Recording => "The log is kept up to now.",
            Busy::Capturing => "The capture is cut short and not saved.",
            Busy::Listening => "The frames heard aren't saved.",
            Busy::DelayTest => "The step under way is put back; the tests so far are kept.",
        }
    }
}

/// Before quitting (`verb` "Quit") or closing a tab (`verb` "Close"):
/// what is running, and whether to keep it or stop it. A burn or a firmware
/// write only lets you wait. `None` with nothing running.
pub fn busy_question(busy: &[Busy], verb: &str) -> Option<Question> {
    let waited_for = [Busy::Flashing, Busy::Burning];
    if let Some(work) = waited_for.into_iter().find(|w| busy.contains(w)) {
        return Some(Question {
            message: work.what().into(),
            detail: work.loses().into(),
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
        assert_eq!(question(TuneState::default(), "Quit"), None);
        let connected = TuneState {
            connected: true,
            unburned: false,
        };
        assert_eq!(question(connected, "Quit"), None, "burned: just go");

        let changed = TuneState {
            connected: true,
            unburned: true,
        };
        let close = question(changed, "Close").expect("asks");
        assert_eq!(
            close.labels(),
            ["Burn and Close", "Close Without Burning", "Cancel"]
        );
        let q = question(changed, "Quit").expect("asks");
        assert_eq!(
            q.labels(),
            ["Burn and Quit", "Quit Without Burning", "Cancel"]
        );
        assert_eq!(q.answer(0), Answer::BurnAndQuit);
        assert_eq!(q.answer(1), Answer::Quit);
        assert_eq!(q.answer(2), Answer::Stay);
        assert_eq!(q.answer(9), Answer::Stay, "a dismissed prompt stays");

        let offline = question(
            TuneState {
                connected: false,
                unburned: true,
            },
            "Quit",
        );
        assert_eq!(offline, None, "kept in the project, nothing to burn to");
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

        // Nor out of its tab, or the project.
        for verb in ["Quit", "Close"] {
            let flash = busy_question(&[Busy::Flashing], verb).expect("asks");
            assert_eq!(flash.message, "Firmware is being written");
            assert_eq!(flash.labels(), ["OK"]);
        }
        assert!(Busy::Flashing.ends_with_tab());
    }
}
