//! Edits on their way to the ECU.
//!
//! An edit goes into the app's copy of the tune first and to the ECU after.
//! When the ECU doesn't take it, the app keeps the value (undoing it could
//! fail the same way, and the ECU may have it after all) and remembers the
//! bytes here: the next edit or burn sends them again, so the two copies
//! can't differ without anyone knowing.

use std::collections::BTreeMap;

use libretune_core::protocol::commands::WriteMemoryParams;
use libretune_core::protocol::{Connection, ProtocolError};
use libretune_core::tune::history::Change;
use libretune_core::tune::TuneCache;

use crate::Backend;

/// Runs of bytes the ECU may hold differently from the app: (page, offset)
/// and length.
#[derive(Debug, Default)]
pub struct UnsentEdits(BTreeMap<(u8, u16), u16>);

impl UnsentEdits {
    pub(crate) fn add(&mut self, page: u8, offset: u16, len: usize) {
        let len = len.min(usize::from(u16::MAX)) as u16;
        let known = self.0.entry((page, offset)).or_default();
        *known = len.max(*known);
    }

    /// `len` bytes at `offset` are on the ECU now.
    fn sent(&mut self, page: u8, offset: u16, len: usize) {
        let end = usize::from(offset) + len;
        self.0.retain(|&(p, at), &mut n| {
            p != page || at < offset || usize::from(at) + usize::from(n) > end
        });
    }

    /// Whether any of these bytes is waiting to be sent.
    pub(crate) fn touches(&self, page: u8, offset: u16, len: usize) -> bool {
        let (start, end) = (usize::from(offset), usize::from(offset) + len);
        self.0.iter().any(|(&(p, at), &n)| {
            p == page && usize::from(at) < end && start < usize::from(at) + usize::from(n)
        })
    }

    /// `page` was read from the ECU: the app has the ECU's bytes now.
    pub(crate) fn forget_page(&mut self, page: u8) {
        self.0.retain(|&(p, _), _| p != page);
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Send everything still waiting, as `cache` has it now. Stops at the
    /// first one the link fails; one the ECU refuses doesn't keep the others
    /// from going out. The first error is returned.
    pub(crate) fn resend(
        &mut self,
        conn: &mut Connection,
        cache: &TuneCache,
    ) -> Result<(), ProtocolError> {
        let mut refused = Ok(());
        for ((page, offset), len) in self.0.clone() {
            let Some(data) = cache.read_bytes(page, offset, len).map(<[u8]>::to_vec) else {
                // The app has no such page any more, so nothing differs.
                self.0.remove(&(page, offset));
                continue;
            };
            match conn.write_memory_verified(WriteMemoryParams {
                can_id: 0,
                page,
                offset,
                data,
            }) {
                Ok(()) => {
                    self.0.remove(&(page, offset));
                }
                Err(e @ ProtocolError::EcuStatusError { .. }) => refused = refused.and(Err(e)),
                Err(e) => return Err(e),
            }
        }
        refused
    }
}

/// Send one edit, already in `cache`, to the ECU. When it fails its bytes are
/// remembered in `unsent`; when it works, what an earlier failure left there
/// goes out too.
pub(crate) fn send_edit(
    conn: &mut Connection,
    cache: Option<&TuneCache>,
    unsent: &mut UnsentEdits,
    edit: WriteMemoryParams,
    verify: bool,
) -> Result<(), ProtocolError> {
    let (page, offset, len) = (edit.page, edit.offset, edit.data.len());
    let sent = if verify {
        conn.write_memory_verified(edit)
    } else {
        conn.write_memory(edit)
    };
    if let Err(e) = sent {
        unsent.add(page, offset, len);
        return Err(e);
    }
    unsent.sent(page, offset, len);
    if let Some(cache) = cache {
        // Still marked when it fails again, and this edit did arrive.
        if let Err(e) = unsent.resend(conn, cache) {
            tracing::warn!("an earlier edit still doesn't reach the ECU: {e}");
        }
    }
    Ok(())
}

/// Ends the message of a failed edit the app kept.
pub(crate) const KEPT: &str =
    "The new value is kept here, and is sent again with your next change or burn.";

/// What the user reads when an edit of `what` didn't reach the ECU.
pub(crate) fn not_sent(what: &str, e: &ProtocolError) -> String {
    format!("{what} didn't reach the ECU: {e}. {KEPT}")
}

/// Whether the edit that failed with `message` is in the tune all the same:
/// a view shows the new value then, not the one before it.
pub fn kept(message: &str) -> bool {
    message.ends_with(KEPT)
}

impl Backend {
    /// What the edits still waiting to be sent change, in the words of the
    /// change history. Takes the definition, so no later lock may be held.
    pub(crate) async fn unsent_label(&self) -> String {
        let def = self.definition.lock().await;
        let unsent = self.ecu_unsent.lock().await;
        let changes: Vec<Change> = unsent
            .0
            .iter()
            .map(|(&(page, offset), &len)| Change {
                page,
                offset,
                before: vec![0; len.into()],
                after: vec![0; len.into()],
            })
            .collect();
        match def.as_ref() {
            Some(def) => crate::history::label(def, &changes),
            None => "The last change".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{kept, UnsentEdits};
    use crate::events::{Event, TuneSource};
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::simulator::{AnswerFate, EcuSimulator};
    use libretune_core::tune::TuneCache;
    use std::sync::Arc;

    /// Two pages on a CRC-framed link, a string, a curve and a test button.
    const TWO_PAGES: &str = r#"
[MegaTune]
signature = "speeduino two pages"

[TunerStudio]
signature = "speeduino two pages"
messageEnvelopeFormat = msEnvelope_1.0

[Constants]
endianness = little
nPages = 2
pageSize = 16, 16
burnCommand = "b%2i", "b%2i"
blockReadTimeout = 300
pageActivationDelay = 10

page = 1
reqFuel = scalar, U08, 0, "ms", 1, 0, 0, 255, 0
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
label = string, ASCII, 2, 4
page = 2
xs = array, U08, 0, [4], "%", 1, 0, 0, 255, 0
ys = array, U08, 4, [4], "%", 1, 0, 0, 255, 0

[CurveEditor]
curve = aCurve, "A Curve"
xBins = xs
yBins = ys

[OutputChannels]
ochBlockSize = 16
rpm = scalar, U16, 4, "rpm", 1, 0

[ControllerCommands]
testInj = "E\x02\x01"
"#;

    /// Connected and read. The caller must hold [`INI_SYMBOLS`].
    async fn connected() -> (Arc<Backend>, Arc<RecordingHost>, EcuSimulator) {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        let def = parse(TWO_PAGES);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        let ecu = connect_simulator(&session).await;
        let sync = session.sync_ecu_data().await.unwrap();
        assert!(sync.success);
        (session, host, ecu)
    }

    async fn cached(session: &Backend, page: u8) -> Vec<u8> {
        let cache = session.tune_cache.lock().await;
        cache.as_ref().unwrap().get_page(page).unwrap().to_vec()
    }

    /// A failed edit's message, checked to say that the value is kept.
    fn kept_error<T>(result: crate::BackendResult<T>) {
        let message = match result {
            Ok(_) => panic!("the ECU never got it"),
            Err(e) => e.to_string(),
        };
        assert!(kept(&message), "{message}");
    }

    #[test]
    fn unsent_bytes_are_forgotten_only_once_all_of_them_went_out() {
        let mut unsent = UnsentEdits::default();
        unsent.add(1, 4, 4);
        unsent.sent(1, 4, 2);
        unsent.sent(0, 0, 16);
        assert!(unsent.touches(1, 7, 1));
        assert!(!unsent.touches(1, 8, 4) && !unsent.touches(1, 0, 4));
        unsent.sent(1, 0, 16);
        assert!(!unsent.touches(1, 0, 16));
    }

    #[tokio::test]
    async fn after_a_test_button_the_next_answers_are_their_own() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, _ecu) = connected().await;
        for _ in 0..3 {
            session
                .execute_controller_command("testInj".into())
                .await
                .unwrap();
        }

        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await[0], 42);
    }

    #[tokio::test]
    async fn a_burn_the_ecu_refuses_or_never_answers_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        session.burn_to_ecu(None).await.unwrap();
        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();

        ecu.refuse_burns(&[0x86]);
        let err = session.burn_to_ecu(None).await.unwrap_err().to_string();
        assert!(err.contains("didn't burn page 0"), "{err}");
        assert!(*session.tune_modified.lock().await, "still not burned");
        ecu.script_answers(&[AnswerFate::Lost]);
        let err = session.burn_to_ecu(None).await.unwrap_err().to_string();
        assert!(err.contains("didn't answer"), "{err}");

        session.burn_to_ecu(None).await.unwrap();
        ecu.reboot();
        assert_eq!(ecu_page(&session, 0).await[0], 42);
    }

    /// Every way to edit: what the ECU didn't take stays in the tune, and
    /// goes out with the next edit that gets through.
    #[tokio::test]
    async fn an_edit_the_ecu_missed_goes_out_with_the_next_one() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        ecu.set_link_dropped(true);
        kept_error(session.update_constant("nCylinders".into(), 5.0).await);
        kept_error(
            session
                .update_constant_string("label".into(), "abcd".into())
                .await,
        );
        kept_error(
            session
                .update_curve_data(
                    "aCurve".into(),
                    Some(vec![5.0, 6.0, 7.0, 8.0]),
                    Some(vec![1.0, 2.0, 3.0, 4.0]),
                )
                .await,
        );
        ecu.set_link_dropped(false);
        assert_ne!(ecu_page(&session, 1).await, cached(&session, 1).await);

        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();

        for page in [0, 1] {
            assert_eq!(ecu_page(&session, page).await, cached(&session, page).await);
        }
        assert_eq!(cached(&session, 0).await[..6], *b"\x2A\x05abcd");
        assert_eq!(cached(&session, 1).await[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[tokio::test]
    async fn a_burn_sends_what_the_ecu_missed_first() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        ecu.set_link_dropped(true);
        kept_error(session.update_constant("reqFuel".into(), 42.0).await);
        let err = session.burn_to_ecu(None).await.unwrap_err().to_string();
        assert!(err.contains("reqFuel") && err.contains("nothing"), "{err}");
        ecu.set_link_dropped(false);

        session.burn_to_ecu(None).await.unwrap();

        ecu.reboot();
        assert_eq!(ecu_page(&session, 0).await[0], 42);
    }

    #[tokio::test]
    async fn an_undo_the_ecu_missed_shows_and_goes_out_later() {
        let _symbols = INI_SYMBOLS.lock().await;
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        let (_dir, project) = crate::test_fixtures::make_project(TWO_PAGES);
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        let ecu = connect_simulator(&session).await;
        session.sync_ecu_data().await.unwrap();
        session.use_ecu_tune().await.unwrap();
        session.start_history().await;
        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();
        session
            .update_constant_array("ys".into(), vec![9.0; 4])
            .await
            .unwrap();
        let loads = || {
            let undone = Event::TuneLoaded(TuneSource::History);
            host.events().iter().filter(|e| **e == undone).count()
        };
        let before = loads();

        ecu.set_link_dropped(true);
        kept_error(session.undo_tune().await);

        assert_eq!(loads(), before + 1, "the views read the tune again");
        assert_eq!(cached(&session, 1).await[4..8], [0; 4]);
        ecu.set_link_dropped(false);
        session
            .update_constant("nCylinders".into(), 3.0)
            .await
            .unwrap();
        for page in [0, 1] {
            assert_eq!(ecu_page(&session, page).await, cached(&session, page).await);
        }
    }

    /// Two operations that take the same locks the other way round wait for
    /// each other for good. While one waits for its first lock it must hold
    /// none of the later ones.
    #[tokio::test]
    async fn waiting_for_an_earlier_lock_holds_no_later_one() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, _ecu) = connected().await;

        let connection = session.connection.lock().await;
        let other = session.clone();
        let edit = tokio::spawn(async move {
            other
                .update_constant_string("label".into(), "ab".into())
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(session.tune_cache.try_lock().is_ok());
        assert!(session.current_tune.try_lock().is_ok());
        drop(connection);
        edit.await.unwrap().unwrap();

        let cache = session.tune_cache.lock().await;
        let other = session.clone();
        let read = tokio::spawn(async move { other.get_tps_calibration_info().await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(session.current_tune.try_lock().is_ok());
        drop(cache);
        read.await.unwrap().unwrap();
    }
}
