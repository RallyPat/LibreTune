//! Sound alerts: watches the live data against the loaded definition's gauge
//! limits. The rules are in [`libretune_core::alerts`]; the app plays the
//! sounds when it gets [`Event::AlertSound`].

use std::collections::HashMap;
use std::time::Instant;

use libretune_core::alerts::{Alert, Kind, Limits, Rule, Side, Watch};

use crate::events::Event;
use crate::ini_meta::GaugeInfo;
use crate::realtime_stream::channel_candidates;
use crate::{Backend, BackendResult};

/// The session's alerts.
#[derive(Debug)]
pub struct SoundAlerts {
    /// `None` while they are switched off.
    watch: Option<Watch>,
    volume: u32,
    clock: Instant,
}

impl Default for SoundAlerts {
    fn default() -> Self {
        Self {
            watch: None,
            volume: 0,
            clock: Instant::now(),
        }
    }
}

/// A channel that can sound, for the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertChannel {
    pub on: bool,
    pub rule: Rule,
}

/// What `channel` measures, by the names definitions use.
fn kind_of(channel: &str) -> Kind {
    let is = |canonical: &str| {
        canonical.eq_ignore_ascii_case(channel)
            || channel_candidates(canonical)
                .iter()
                .any(|c| c.eq_ignore_ascii_case(channel))
    };
    if is("coolant") {
        Kind::Coolant
    } else if is("oilPressure") {
        Kind::OilPressure
    } else if is("battery") {
        Kind::Battery
    } else if is("afr") || is("lambda") {
        Kind::Mixture
    } else if channel.to_lowercase().contains("knock") {
        Kind::Knock
    } else {
        Kind::Other
    }
}

/// The channels whose gauges have a limit that means something, by label.
/// A channel with several gauges takes the first by name that has one.
fn rules(mut gauges: Vec<GaugeInfo>) -> Vec<Rule> {
    gauges.sort_by(|a, b| a.name.cmp(&b.name));
    let mut rules: Vec<Rule> = Vec::new();
    for g in gauges {
        if rules.iter().any(|r| r.channel == g.channel) {
            continue;
        }
        let kind = kind_of(&g.channel);
        let limits = Limits {
            low_danger: Some(g.low_danger),
            low_warning: Some(g.low_warning),
            high_warning: Some(g.high_warning),
            high_danger: Some(g.high_danger),
        }
        .meant(kind, g.lo, g.hi);
        if limits.is_empty() {
            continue;
        }
        let label = match g.title.trim() {
            "" => g.channel.clone(),
            title => title.to_string(),
        };
        rules.push(Rule {
            channel: g.channel,
            label,
            units: g.units,
            digits: g.digits,
            kind,
            limits,
            span: (g.hi - g.lo).abs(),
        });
    }
    rules.sort_by_key(|r| (!r.kind.on_by_default(), r.label.to_lowercase()));
    rules
}

/// The note an alert leaves in a recording: "Coolant temp 97 C, over 95".
fn marker_text(a: &Alert) -> String {
    let digits = a.digits as usize;
    let unit = match a.units.trim() {
        "" => String::new(),
        unit => format!(" {unit}"),
    };
    let side = match a.side {
        Side::High => "over",
        Side::Low => "under",
    };
    format!(
        "{} {:.digits$}{unit}, {side} {:.digits$}",
        a.label, a.value, a.limit
    )
}

impl Backend {
    /// The channels that can sound, the ones that do without being picked
    /// first. Empty with no definition loaded.
    pub async fn sound_alert_channels(&self) -> Vec<AlertChannel> {
        let picked = self.load_settings().sound_alert_channels;
        let Ok(gauges) = self.get_gauge_configs().await else {
            return Vec::new();
        };
        // AFR and lambda are one reading: only the first sounds by itself.
        let mut mixture = false;
        rules(gauges)
            .into_iter()
            .map(|rule| {
                let again = rule.kind == Kind::Mixture && std::mem::replace(&mut mixture, true);
                let by_default = rule.kind.on_by_default() && !again;
                AlertChannel {
                    on: picked.get(&rule.channel).copied().unwrap_or(by_default),
                    rule,
                }
            })
            .collect()
    }

    /// Let a channel sound, or not.
    pub async fn set_sound_alert_channel(&self, channel: String, on: bool) -> BackendResult<()> {
        self.with_settings(|s| s.sound_alert_channels.insert(channel, on));
        self.refresh_sound_alerts().await;
        Ok(())
    }

    /// Read the settings and the gauges' limits again. Alerts that are on
    /// stay on where their limits are the same.
    pub async fn refresh_sound_alerts(&self) {
        let settings = self.load_settings();
        let rules = match settings.sound_alerts_enabled {
            true => self.sound_alert_channels().await,
            false => Vec::new(),
        }
        .into_iter()
        .filter(|c| c.on)
        .map(|c| c.rule)
        .collect();
        let mut state = self.sound_alerts.lock().await;
        state.volume = settings.sound_alerts_volume;
        let before = state.alerts();
        match &mut state.watch {
            _ if !settings.sound_alerts_enabled => state.watch = None,
            Some(watch) => watch.set_rules(rules),
            None => state.watch = Some(Watch::new(rules)),
        }
        let now = state.alerts();
        drop(state);
        if now != before {
            self.host.emit(Event::Alerts(now));
        }
    }

    /// Silence the alerts that are on, until each is over or gets worse.
    pub async fn mute_sound_alerts(&self) {
        let mut state = self.sound_alerts.lock().await;
        if state.watch.as_mut().is_some_and(Watch::mute) {
            self.host.emit(Event::Alerts(state.alerts()));
        }
    }

    /// The live data stopped for good: no alert is on.
    pub async fn end_sound_alerts(&self) {
        let mut state = self.sound_alerts.lock().await;
        // Starting again, perhaps with another ECU: nothing is known of its
        // sensors yet.
        let on = !state.alerts().is_empty();
        state.watch = None;
        drop(state);
        if on {
            self.host.emit(Event::Alerts(Vec::new()));
        }
    }

    /// A frame of live data. Never holds the stream up: with the alerts
    /// being changed, this frame isn't looked at.
    pub(crate) async fn feed_sound_alerts(&self, data: &HashMap<String, f64>) {
        let now = match self.sound_alerts.try_lock() {
            Ok(state) if state.watch.is_some() => state.clock.elapsed().as_secs_f64(),
            _ => return,
        };
        self.feed_sound_alerts_at(now, data).await;
    }

    async fn feed_sound_alerts_at(&self, now: f64, data: &HashMap<String, f64>) {
        let Ok(mut state) = self.sound_alerts.try_lock() else {
            return;
        };
        let volume = state.volume;
        let Some(watch) = &mut state.watch else {
            return;
        };
        let tick = watch.tick(now, data);
        let alerts = tick.changed.then(|| watch.alerts());
        drop(state);
        if let Some(alerts) = alerts {
            self.host.emit(Event::Alerts(alerts));
        }
        if let Some(level) = tick.sound {
            self.host.emit(Event::AlertSound { level, volume });
        }
        for alert in tick.started {
            // Refused when nothing is being recorded.
            if let Ok(marker) = self.add_log_marker(marker_text(&alert)).await {
                self.host.emit(Event::LogMarkerAdded(marker));
            }
        }
    }

    /// The ECU didn't answer.
    pub(crate) async fn sound_alerts_without_data(&self) {
        let Ok(mut state) = self.sound_alerts.try_lock() else {
            return;
        };
        let now = state.clock.elapsed().as_secs_f64();
        if state.watch.as_mut().is_some_and(|w| w.no_data(now)) {
            self.host.emit(Event::Alerts(Vec::new()));
        }
    }
}

impl SoundAlerts {
    fn alerts(&self) -> Vec<Alert> {
        self.watch.as_ref().map(Watch::alerts).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{kind_of, marker_text, rules};
    use crate::events::Event;
    use crate::ini_meta::GaugeInfo;
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::alerts::{Alert, Kind, Level, Side};
    use std::collections::HashMap;
    use std::sync::Arc;

    fn gauge(name: &str, channel: &str, range: (f64, f64), limits: [f64; 4]) -> GaugeInfo {
        GaugeInfo {
            name: name.into(),
            channel: channel.into(),
            title: format!("{name} title"),
            units: "C".into(),
            lo: range.0,
            hi: range.1,
            low_danger: limits[0],
            low_warning: limits[1],
            high_warning: limits[2],
            high_danger: limits[3],
            digits: 0,
        }
    }

    #[test]
    fn channels_are_known_by_the_names_definitions_use() {
        for (channel, kind) in [
            ("coolant", Kind::Coolant),
            ("CLTValue", Kind::Coolant),
            ("oilPressure", Kind::OilPressure),
            ("VBatt", Kind::Battery),
            ("batteryVoltage", Kind::Battery),
            ("AFRValue", Kind::Mixture),
            ("lambdaValue", Kind::Mixture),
            ("m_knockLevel", Kind::Knock),
            ("RPMValue", Kind::Other),
            ("egt1", Kind::Other),
        ] {
            assert_eq!(kind_of(channel), kind, "{channel}");
        }
    }

    #[test]
    fn gauges_without_a_limit_that_means_something_are_left_out() {
        let all = rules(vec![
            // No limits: they're at the ends.
            gauge("map", "map", (0., 255.), [0., 0., 255., 255.]),
            // Two gauges of one channel: the one with limits.
            gauge("clt1", "coolant", (0., 140.), [0., 0., 140., 140.]),
            gauge("clt2", "coolant", (0., 140.), [0., 1., 95., 110.]),
            gauge("egt", "egt1", (0., 1200.), [0., 0., 900., 1000.]),
        ]);
        let got: Vec<_> = all.iter().map(|r| (r.label.as_str(), r.kind)).collect();
        assert_eq!(
            got,
            [("clt2 title", Kind::Coolant), ("egt title", Kind::Other)],
            "the ones on by themselves first"
        );
    }

    #[test]
    fn a_marker_says_what_happened() {
        let alert = Alert {
            channel: "oil".into(),
            label: "Oil pressure".into(),
            units: "kPa".into(),
            digits: 0,
            level: Level::Danger,
            side: Side::Low,
            limit: 35.,
            value: 21.4,
            muted: false,
        };
        assert_eq!(marker_text(&alert), "Oil pressure 21 kPa, under 35");
    }

    /// The demo's definition with alerts switched on.
    async fn demo() -> (Arc<Backend>, Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        session.set_demo_mode(true).await.unwrap();
        session.stop_realtime_stream().await.unwrap();
        (session, host)
    }

    async fn turn_on(session: &Backend) {
        session
            .update_setting("sound_alerts_enabled".into(), "true".into())
            .await
            .unwrap();
    }

    /// Ten seconds of the engine at 3,000 rpm with this coolant temperature,
    /// from `at`.
    async fn drive(session: &Backend, at: f64, coolant: f64) {
        let data = HashMap::from([("rpm".into(), 3000.), ("coolant".into(), coolant)]);
        for i in 0..100 {
            session
                .feed_sound_alerts_at(at + i as f64 * 0.1, &data)
                .await;
        }
    }

    fn alert_events(host: &RecordingHost) -> Vec<Event> {
        host.events()
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::Alerts(_) | Event::AlertSound { .. } | Event::LogMarkerAdded(_)
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn off_by_default_and_quiet() {
        let (session, host) = demo().await;
        session.refresh_sound_alerts().await;
        drive(&session, 10., 130.).await;
        assert_eq!(alert_events(&host), []);
    }

    #[tokio::test]
    async fn a_hot_engine_sounds_and_can_be_muted() {
        let (session, host) = demo().await;
        turn_on(&session).await;
        drive(&session, 10., 85.).await;
        assert_eq!(alert_events(&host), []);

        drive(&session, 20., 100.).await;
        let events = alert_events(&host);
        let [Event::Alerts(on), Event::AlertSound { level, volume }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!((on.len(), on[0].limit), (1, 95.));
        assert_eq!((*level, *volume), (Level::Warning, 70));

        session.mute_sound_alerts().await;
        session.mute_sound_alerts().await;
        session.end_sound_alerts().await;
        session.end_sound_alerts().await;
        let events = alert_events(&host);
        let [_, _, Event::Alerts(muted), Event::Alerts(over)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert!(muted[0].muted && over.is_empty());
    }

    #[tokio::test]
    async fn an_alert_is_marked_in_the_recording() {
        let (session, host) = demo().await;
        turn_on(&session).await;
        session.start_logging(None).await.unwrap();
        drive(&session, 10., 85.).await;
        drive(&session, 20., 100.).await;
        session.stop_logging().await.unwrap();
        let marked: Vec<String> = alert_events(&host)
            .into_iter()
            .filter_map(|e| match e {
                Event::LogMarkerAdded(m) => Some(m.text),
                _ => None,
            })
            .collect();
        assert_eq!(marked.len(), 1);
        assert!(marked[0].contains("100") && marked[0].ends_with("over 95.0"));
    }

    /// The demo idles and blips the throttle: nothing is wrong with it.
    #[tokio::test]
    async fn the_demo_is_quiet_with_the_channels_on_by_themselves() {
        let (session, host) = demo().await;
        turn_on(&session).await;
        let mut engine = libretune_core::demo::DemoSimulator::new();
        for i in 1..3000u64 {
            let mut data = engine.update(i * 100);
            crate::realtime_stream::apply_channel_aliases(&mut data);
            session.feed_sound_alerts_at(i as f64 * 0.1, &data).await;
        }
        assert_eq!(alert_events(&host), []);
    }

    #[tokio::test]
    async fn a_channel_left_out_stays_quiet_and_an_alert_that_is_on_ends() {
        let (session, host) = demo().await;
        turn_on(&session).await;
        let channels = session.sound_alert_channels().await;
        let on = |name: &str| {
            channels
                .iter()
                .find(|c| c.rule.channel == name)
                .unwrap_or_else(|| panic!("{name}"))
                .on
        };
        assert!(on("coolant") && on("oilPressure") && on("VBatt") && !on("egt1"));
        assert!(on("AFRValue") && !on("lambdaValue"), "one sound for lean");

        drive(&session, 10., 85.).await;
        drive(&session, 20., 100.).await;
        session
            .set_sound_alert_channel("coolant".into(), false)
            .await
            .unwrap();
        assert_eq!(
            alert_events(&host).last(),
            Some(&Event::Alerts(Vec::new())),
            "gone at once"
        );
        let before = alert_events(&host).len();
        drive(&session, 40., 120.).await;
        assert_eq!(alert_events(&host).len(), before);
    }
}
