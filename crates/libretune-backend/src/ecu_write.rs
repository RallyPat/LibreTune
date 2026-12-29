//! Edits on their way to the ECU, and what is known about its flash.
//!
//! An edit goes into the app's copy of the tune first and to the ECU after.
//! When the ECU doesn't take it, the app keeps the value (undoing it could
//! fail the same way, and the ECU may have it after all) and remembers the
//! bytes here: the next edit or burn sends them again, so the two copies
//! can't differ without anyone knowing.

use std::collections::{BTreeMap, HashMap};

use libretune_core::ini::Constant;
use libretune_core::protocol::commands::WriteMemoryParams;
use libretune_core::protocol::{Connection, ProtocolError};
use libretune_core::tune::history::Change;
use libretune_core::tune::TuneCache;

use crate::Backend;

/// Edits the ECU may not have: the bytes of each, by its page and offset. No
/// two overlap.
///
/// The bytes themselves, not only where they are: by the time they go out,
/// the app's tune may be another one, which nobody asked to send.
#[derive(Debug, Default, Clone)]
pub struct UnsentEdits(BTreeMap<(u8, u16), Vec<u8>>);

impl UnsentEdits {
    pub(crate) fn add(&mut self, page: u8, offset: u16, bytes: &[u8]) {
        self.forget(page, offset, bytes.len());
        self.0.insert((page, offset), bytes.to_vec());
    }

    /// `len` bytes at `offset` don't wait any more; the rest of an edit they
    /// were part of still does.
    fn forget(&mut self, page: u8, offset: u16, len: usize) {
        let (start, end) = (usize::from(offset), usize::from(offset) + len);
        for ((p, at), bytes) in std::mem::take(&mut self.0) {
            let (from, to) = (usize::from(at), usize::from(at) + bytes.len());
            if p != page || to <= start || end <= from {
                self.0.insert((p, at), bytes);
                continue;
            }
            if from < start {
                self.0.insert((p, at), bytes[..start - from].to_vec());
            }
            if end < to {
                self.0.insert((p, end as u16), bytes[end - from..].to_vec());
            }
        }
    }

    /// Whether any of these bytes is waiting to be sent.
    pub(crate) fn touches(&self, page: u8, offset: u16, len: usize) -> bool {
        let (start, end) = (usize::from(offset), usize::from(offset) + len);
        self.0.iter().any(|(&(p, at), bytes)| {
            p == page && usize::from(at) < end && start < usize::from(at) + bytes.len()
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The app's pages are put back to what they were with `before`: so are
    /// the edits that waited then, under any made since.
    pub(crate) fn put_back(&mut self, before: UnsentEdits) {
        for ((page, offset), bytes) in std::mem::replace(self, before).0 {
            self.add(page, offset, &bytes);
        }
    }

    /// `page` was read from the ECU: the app has the ECU's bytes now.
    pub(crate) fn forget_page(&mut self, page: u8) {
        self.0.retain(|&(p, _), _| p != page);
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Send everything still waiting. Stops at the first one the link fails;
    /// one the ECU refuses doesn't keep the others from going out. The first
    /// error is returned.
    pub(crate) fn resend(&mut self, conn: &mut Connection) -> Result<(), ProtocolError> {
        let mut refused = Ok(());
        for ((page, offset), data) in self.0.clone() {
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

/// Send one edit, already in the app's tune, to the ECU. When it fails its
/// bytes are remembered in `unsent`; when it works, what an earlier failure
/// left there goes out too.
pub(crate) fn send_edit(
    conn: &mut Connection,
    unsent: &mut UnsentEdits,
    edit: WriteMemoryParams,
    verify: bool,
) -> Result<(), ProtocolError> {
    let (page, offset, data) = (edit.page, edit.offset, edit.data.clone());
    let sent = if verify {
        conn.write_memory_verified(edit)
    } else {
        conn.write_memory(edit)
    };
    if let Err(e) = sent {
        unsent.add(page, offset, &data);
        return Err(e);
    }
    unsent.forget(page, offset, data.len());
    // Still marked when it fails again, and this edit did arrive.
    if let Err(e) = unsent.resend(conn) {
        tracing::warn!("an earlier edit still doesn't reach the ECU: {e}");
    }
    Ok(())
}

/// A change made of several edits, such as a table's axes and its cells: all
/// of them go into the tune, also after one the ECU missed. Half a change is
/// worse than none.
#[derive(Default)]
pub(crate) struct Together(Option<String>);

impl Together {
    /// One of the edits is made. Only an error that isn't about the ECU
    /// missing it stops the change.
    pub(crate) fn step<E: ToString>(&mut self, made: Result<(), E>) -> Result<(), String> {
        match made.map_err(|e| e.to_string()) {
            Err(e) if kept(&e) => {
                self.0.get_or_insert(e);
                Ok(())
            }
            made => made,
        }
    }

    /// All of them are made: the first one's error if the ECU still lacks
    /// something. A later edit may have taken the earlier ones with it.
    pub(crate) async fn done(self, backend: &Backend) -> Result<(), String> {
        match self.0 {
            Some(e) if !backend.ecu_unsent.lock().await.is_empty() => Err(e),
            _ => Ok(()),
        }
    }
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

/// Ends the message of a failed burn when all of the tune did reach the ECU.
const UNSAVED: &str = "The ECU runs the tune now, but loses it when it is turned off: burn again.";

/// What the user reads when the ECU took a whole tune and didn't burn it.
pub(crate) fn not_burned(e: &str) -> String {
    format!("{e}. {UNSAVED}")
}

/// Whether what failed with `message` is only the burn: the ECU runs the
/// tune that was sent.
pub fn sent_but_not_burned(message: &str) -> bool {
    message.ends_with(UNSAVED)
}

/// A page as the ECU last had it, for the bytes that are known.
type KnownPage = Vec<Option<u8>>;

/// Pages that were changed on the ECU and not burned when the link closed.
/// An ECU that wasn't turned off still runs those changes.
#[derive(Debug, Default)]
pub struct UnburnedPages(HashMap<u8, KnownPage>);

impl UnburnedPages {
    /// `conn` is about to close: keep what it wrote and didn't burn.
    fn note(&mut self, conn: &Connection, cache: Option<&TuneCache>, unsent: &UnsentEdits) {
        self.0.retain(|&page, _| !conn.is_burned(page));
        for page in conn.dirty_pages() {
            let Some(data) = cache.and_then(|c| c.get_page(page)) else {
                continue;
            };
            let known = data
                .iter()
                .enumerate()
                .map(|(i, b)| (!unsent.touches(page, i as u16, 1)).then_some(*b))
                .collect();
            self.0.insert(page, known);
        }
    }

    /// Whether the ECU, whose pages were just read, still runs changes it
    /// hasn't burned. A page that reads differently now (the ECU was turned
    /// off, or is another one) is forgotten; one that couldn't be read isn't.
    pub(crate) fn still_there(
        &mut self,
        conn: &mut Connection,
        ecu: &HashMap<u8, Vec<u8>>,
    ) -> bool {
        self.0.retain(|page, known| {
            !conn.is_burned(*page)
                && ecu.get(page).is_none_or(|now| {
                    now.len() == known.len()
                        && known
                            .iter()
                            .zip(now)
                            .all(|(k, n)| k.is_none_or(|k| k == *n))
                })
        });
        for page in self.0.keys() {
            conn.expect_unburned(*page);
        }
        !self.0.is_empty() || !conn.dirty_pages().is_empty()
    }
}

impl Backend {
    /// Whether the app's tune has these values and the ECU may not: what
    /// shows them reads the tune then, or the user's next edit would start
    /// from the old ones.
    pub(crate) async fn ecu_missed(&self, constants: &[&Constant]) -> bool {
        let unsent = self.ecu_unsent.lock().await;
        constants.iter().any(|c| {
            // An option's own size is 0: it shares its bytes with others.
            let (offset, len) = match (c.bit_position, c.bit_size) {
                (Some(at), Some(bits)) => (
                    c.offset + u16::from(at / 8),
                    usize::from(at % 8 + bits).div_ceil(8),
                ),
                _ => (c.offset, c.size_bytes()),
            };
            !c.is_pc_variable && unsent.touches(c.page, offset, len)
        })
    }

    /// Before `conn` goes away: remember its unburned changes. The caller
    /// holds the connection lock.
    // `&mut` because a shared `Connection` can't be held over an await.
    pub(crate) async fn note_unburned(&self, conn: &mut Connection) {
        let cache = self.tune_cache.lock().await;
        let unsent = self.ecu_unsent.lock().await;
        self.ecu_unburned
            .lock()
            .await
            .note(conn, cache.as_ref(), &unsent);
    }

    /// What the edits still waiting to be sent change, in the words of the
    /// change history. Takes the definition, so no later lock may be held.
    pub(crate) async fn unsent_label(&self) -> String {
        let def = self.definition.lock().await;
        let unsent = self.ecu_unsent.lock().await;
        let changes: Vec<Change> = unsent
            .0
            .iter()
            .map(|(&(page, offset), bytes)| Change {
                page,
                offset,
                before: vec![0; bytes.len()],
                after: bytes.clone(),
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
    use crate::test_fixtures::{connect_simulator, ecu_page, make_project, parse, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::protocol::ConnectionConfig;
    use libretune_core::simulator::{AnswerFate, EcuSimulator};
    use libretune_core::tune::{TuneCache, TuneFile, TuneValue};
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
burnPending = bits, U08, 9, [4:4]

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
        assert!(sync.success && !sync.still_unburned);
        (session, host, ecu)
    }

    /// Connect again to an ECU that is still there.
    async fn reconnect(session: &Arc<Backend>, ecu: &EcuSimulator) {
        let channel = ecu.channel();
        session
            .connect_with(ConnectionConfig::default(), move |conn| {
                conn.connect_with_channel(Box::new(channel))
            })
            .await
            .unwrap();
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
        unsent.add(1, 4, &[1, 2, 3, 4]);
        unsent.forget(1, 5, 1);
        unsent.forget(0, 0, 16);
        assert!(unsent.touches(1, 4, 1) && !unsent.touches(1, 5, 1));
        assert!(!unsent.touches(1, 8, 4) && !unsent.touches(1, 0, 4));
        // A newer edit replaces what it covers of an older one.
        unsent.add(1, 7, &[9, 8]);
        let left: Vec<_> = unsent.0.clone().into_iter().collect();
        assert_eq!(
            left,
            [((1, 4), vec![1]), ((1, 6), vec![3]), ((1, 7), vec![9, 8]),]
        );
        unsent.forget(1, 0, 16);
        assert!(unsent.is_empty());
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
    async fn an_edit_before_a_reconnect_is_burned_after_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        session
            .update_constant_array("ys".into(), vec![42.0; 4])
            .await
            .unwrap();
        session.disconnect_ecu().await.unwrap();
        reconnect(&session, &ecu).await;
        let sync = session.sync_ecu_data().await.unwrap();
        assert!(sync.still_unburned, "the ECU wasn't turned off");

        session.burn_to_ecu(None).await.unwrap();

        assert!(!session.sync_ecu_data().await.unwrap().still_unburned);
        ecu.reboot();
        assert_eq!(ecu_page(&session, 1).await[4..8], [42; 4]);
    }

    /// Opening a project closes the link too.
    #[tokio::test]
    async fn an_edit_is_still_unburned_after_opening_a_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();
        let (_dir, project) = make_project(TWO_PAGES);
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();
        reconnect(&session, &ecu).await;
        assert!(session.sync_ecu_data().await.unwrap().still_unburned);
    }

    /// The ECU lost the edit at power-off, so nothing is waiting for a burn.
    #[tokio::test]
    async fn an_ecu_that_was_turned_off_has_nothing_unburned() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        session
            .update_constant("reqFuel".into(), 42.0)
            .await
            .unwrap();
        session.disconnect_ecu().await.unwrap();
        ecu.reboot();
        reconnect(&session, &ecu).await;
        assert!(!session.sync_ecu_data().await.unwrap().still_unburned);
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

    /// What the ECU still has differs from the tune, and an edit made from it
    /// would undo the one it missed.
    #[tokio::test]
    async fn an_edit_the_ecu_missed_reads_as_it_was_edited() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        ecu.set_link_dropped(true);
        let (x, y) = (vec![5.0, 6.0, 7.0, 8.0], vec![1.0, 2.0, 3.0, 4.0]);
        kept_error(
            session
                .update_curve_data("aCurve".into(), Some(y.clone()), Some(x.clone()))
                .await,
        );
        kept_error(session.update_constant("nCylinders".into(), 5.0).await);
        kept_error(
            session
                .update_constant_string("label".into(), "abcd".into())
                .await,
        );

        for dropped in [true, false] {
            ecu.set_link_dropped(dropped);
            let curve = session.get_curve_data("aCurve".into()).await.unwrap();
            assert_eq!((&curve.x_bins, &curve.y_bins), (&x, &y));
            let read = session.get_constant_value("nCylinders".into()).await;
            assert_eq!(read.unwrap(), 5.0);
            let read = session.get_constant_string_value("label".into()).await;
            assert_eq!(read.unwrap(), "abcd");
        }
    }

    #[tokio::test]
    async fn all_of_a_change_is_kept_when_the_ecu_misses_its_first_part() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        let preset = |fuel| vec![("reqFuel".into(), fuel), ("nCylinders".into(), fuel)];
        ecu.set_link_dropped(true);
        kept_error(session.apply_preset(preset(5.0)).await);
        assert_eq!(cached(&session, 0).await[..2], [5, 5]);
        ecu.set_link_dropped(false);

        // The second part takes the first with it: nothing is left to tell.
        ecu.script_answers(&[AnswerFate::Lost]);
        session.apply_preset(preset(6.0)).await.unwrap();
        assert_eq!(ecu_page(&session, 0).await[..2], [6, 6]);
    }

    /// The tune was replaced by another one, which the user may not have
    /// wanted on the ECU: nothing of it goes there with a later edit.
    #[tokio::test]
    async fn another_tune_never_goes_out_as_an_edit_the_ecu_missed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        let on_the_ecu = ecu_page(&session, 1).await;
        ecu.set_link_dropped(true);
        kept_error(
            session
                .update_constant_array("ys".into(), vec![42.0; 4])
                .await,
        );
        ecu.set_link_dropped(false);
        let mut other = TuneFile::new("speeduino two pages");
        other
            .constants
            .insert("ys".into(), TuneValue::Array(vec![7.0; 4]));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.msq");
        other.save(&path).unwrap();
        session
            .load_tune(path.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert_eq!(cached(&session, 1).await[4..8], [7; 4]);

        session
            .update_constant("reqFuel".into(), 5.0)
            .await
            .unwrap();
        session.burn_to_ecu(None).await.unwrap();

        assert_eq!(ecu_page(&session, 1).await, on_the_ecu);
    }

    /// Something else changed the tune's pages here, but not on the ECU.
    #[tokio::test]
    async fn what_goes_out_again_is_the_edit_and_not_what_replaced_it() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        ecu.set_link_dropped(true);
        kept_error(
            session
                .update_constant_array("ys".into(), vec![42.0; 4])
                .await,
        );
        ecu.set_link_dropped(false);
        if let Some(cache) = session.tune_cache.lock().await.as_mut() {
            cache.load_page(1, vec![7; 16]);
        }

        session
            .update_constant("reqFuel".into(), 5.0)
            .await
            .unwrap();

        assert_eq!(ecu_page(&session, 1).await[4..8], [42; 4]);
    }

    #[tokio::test]
    async fn a_reconnect_that_cant_read_every_page_forgets_no_edit() {
        let _symbols = INI_SYMBOLS.lock().await;
        for saved in [false, true] {
            let (session, _, ecu) = connected().await;
            ecu.set_link_dropped(true);
            kept_error(session.update_constant("reqFuel".into(), 42.0).await);
            ecu.set_link_dropped(false);
            *session.tune_modified.lock().await = !saved;
            session.disconnect_ecu().await.unwrap();
            reconnect(&session, &ecu).await;
            ecu.set_page_unreadable(1, true);

            assert!(!session.sync_ecu_data().await.unwrap().success);

            assert_eq!(cached(&session, 0).await[0], 42, "saved: {saved}");
            session.burn_to_ecu(None).await.unwrap();
            ecu.reboot();
            assert_eq!(ecu_page(&session, 0).await[0], 42, "saved: {saved}");
        }
    }

    #[tokio::test]
    async fn a_page_that_couldnt_be_read_is_still_not_burned() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _, ecu) = connected().await;
        session
            .update_constant_array("ys".into(), vec![42.0; 4])
            .await
            .unwrap();
        session.disconnect_ecu().await.unwrap();
        reconnect(&session, &ecu).await;
        for unreadable in [true, false] {
            ecu.set_page_unreadable(1, unreadable);
            let sync = session.sync_ecu_data().await.unwrap();
            assert!(sync.still_unburned, "unreadable: {unreadable}");
        }

        // It is known to have changed, so a burn has to store it.
        ecu.never_burn(1, 0x84);
        let err = session.burn_to_ecu(None).await.unwrap_err().to_string();
        assert!(err.contains("didn't burn page 1"), "{err}");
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
