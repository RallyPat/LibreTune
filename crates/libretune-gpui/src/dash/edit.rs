//! The designer's model: the cards and lights being edited, in order, with
//! undo, and how they go back into the dashboard file.
//!
//! Each card and light keeps the cluster it came from, so a saved file
//! keeps its clusters (and their conditions); within each, the gauges are
//! written in the cards' order, then the lights, and the cluster is marked
//! as laid out by the app (`lt_grid`), so the order is read back as the
//! grid's.

use libretune_core::dash::{
    DashComponent, DashFile, GaugeCluster, GaugeConfig, GaugePainter, IndicatorConfig,
};

use super::model::{gauge_order, indicator_order, Kind, Tile};

#[derive(Clone, Debug)]
pub struct Card {
    pub cluster: usize,
    pub gauge: GaugeConfig,
}

#[derive(Clone, Debug)]
pub struct Light {
    pub cluster: usize,
    pub indicator: IndicatorConfig,
}

/// How many steps Undo keeps.
const UNDO: usize = 100;

/// What is being typed into.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    Card(usize),
    Light(usize),
}

type Snapshot = (Vec<Card>, Vec<Light>);

pub struct Layout {
    pub cards: Vec<Card>,
    pub lights: Vec<Light>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The card or light whose settings are being typed into: further
    /// changes to it join the last step instead of making new ones.
    typing: Option<Typing>,
}

/// The cluster (by index) that holds this very component.
fn cluster_of(clusters: &[&GaugeCluster], is: impl Fn(&DashComponent) -> bool) -> usize {
    clusters
        .iter()
        .position(|c| c.components.iter().any(&is))
        .unwrap_or(0)
}

impl Layout {
    pub fn from_file(file: &DashFile) -> Self {
        let clusters: Vec<&GaugeCluster> = file.clusters().collect();
        let cards = gauge_order(file)
            .into_iter()
            .map(|p| Card {
                cluster: cluster_of(
                    &clusters,
                    |c| matches!(c, DashComponent::Gauge(g) if std::ptr::eq(g.as_ref(), p.item)),
                ),
                gauge: p.item.clone(),
            })
            .collect();
        let lights = indicator_order(file)
            .into_iter()
            .map(|p| Light {
                cluster: cluster_of(&clusters, |c| {
                    matches!(c, DashComponent::Indicator(i) if std::ptr::eq(i.as_ref(), p.item))
                }),
                indicator: p.item.clone(),
            })
            .collect();
        Self {
            cards,
            lights,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
        }
    }

    /// Change the cards and lights as one step to undo.
    pub fn change(&mut self, f: impl FnOnce(&mut Vec<Card>, &mut Vec<Light>)) {
        let before = (self.cards.clone(), self.lights.clone());
        f(&mut self.cards, &mut self.lights);
        self.undo.push(before);
        if self.undo.len() > UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.typing = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn now(&mut self) -> Snapshot {
        (
            std::mem::take(&mut self.cards),
            std::mem::take(&mut self.lights),
        )
    }

    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else {
            return false;
        };
        let now = self.now();
        self.redo.push(now);
        (self.cards, self.lights) = before;
        self.typing = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else {
            return false;
        };
        let now = self.now();
        self.undo.push(now);
        (self.cards, self.lights) = after;
        self.typing = None;
        true
    }

    /// Whether anything was changed since opening.
    pub fn changed(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Move card `from` to where card `to` is.
    pub fn move_card(&mut self, from: usize, to: usize) {
        let n = self.cards.len();
        if from == to || from >= n || to >= n {
            return;
        }
        self.change(|cards, _| {
            let card = cards.remove(from);
            cards.insert(to, card);
        });
    }

    /// A copy of card `i` right after it, with a new id; its index.
    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let mut card = self.cards.get(i)?.clone();
        card.gauge.id = self.new_id();
        self.change(|cards, _| cards.insert(i + 1, card));
        Some(i + 1)
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.cards.len() {
            self.change(|cards, _| {
                cards.remove(i);
            });
        }
    }

    /// A new card at the end; its index.
    pub fn add(&mut self, mut gauge: GaugeConfig) -> usize {
        gauge.id = self.new_id();
        let card = Card { cluster: 0, gauge };
        self.change(|cards, _| cards.push(card));
        self.cards.len() - 1
    }

    /// Change card `i`'s settings as one step (nothing when they are the
    /// same).
    pub fn set(&mut self, i: usize, gauge: GaugeConfig) {
        if self.cards.get(i).is_some_and(|c| !same(&c.gauge, &gauge)) {
            self.change(|cards, _| cards[i].gauge = gauge);
        }
    }

    /// Card `i`'s settings as typed: the first change is a step, the
    /// following ones join it until something else changes.
    pub fn type_into(&mut self, i: usize, gauge: GaugeConfig) {
        if self.cards.get(i).is_none_or(|c| same(&c.gauge, &gauge)) {
            return;
        }
        if self.typing == Some(Typing::Card(i)) {
            self.cards[i].gauge = gauge;
        } else {
            self.change(|cards, _| cards[i].gauge = gauge);
            self.typing = Some(Typing::Card(i));
        }
    }

    /// A new light at the end; its index.
    pub fn add_light(&mut self, mut indicator: IndicatorConfig) -> usize {
        indicator.id = self.new_id();
        let light = Light {
            cluster: 0,
            indicator,
        };
        self.change(|_, lights| lights.push(light));
        self.lights.len() - 1
    }

    pub fn remove_light(&mut self, i: usize) {
        if i < self.lights.len() {
            self.change(|_, lights| {
                lights.remove(i);
            });
        }
    }

    /// Change light `i` as one step.
    pub fn set_light(&mut self, i: usize, indicator: IndicatorConfig) {
        if self
            .lights
            .get(i)
            .is_some_and(|l| !same(&l.indicator, &indicator))
        {
            self.change(|_, lights| lights[i].indicator = indicator);
        }
    }

    /// Light `i` as typed (see [`Layout::type_into`]).
    pub fn type_into_light(&mut self, i: usize, indicator: IndicatorConfig) {
        if self
            .lights
            .get(i)
            .is_none_or(|l| same(&l.indicator, &indicator))
        {
            return;
        }
        if self.typing == Some(Typing::Light(i)) {
            self.lights[i].indicator = indicator;
        } else {
            self.change(|_, lights| lights[i].indicator = indicator);
            self.typing = Some(Typing::Light(i));
        }
    }

    /// Typing is over (another card or field was picked).
    pub fn stop_typing(&mut self) {
        self.typing = None;
    }

    /// An id no card or light has.
    fn new_id(&self) -> String {
        (1..)
            .map(|n| format!("card_{n}"))
            .find(|id| {
                !self.cards.iter().any(|c| &c.gauge.id == id)
                    && !self.lights.iter().any(|l| &l.indicator.id == id)
            })
            .unwrap_or_default()
    }

    /// The file with these cards and lights: each cluster's gauges in the
    /// cards' order, then its lights, marked as laid out on the grid.
    pub fn apply(&self, file: &DashFile) -> DashFile {
        let mut out = file.clone();
        let count = 1 + out.additional_clusters.len();
        for (index, cluster) in out.clusters_mut().enumerate() {
            let here = |c: usize| c.min(count - 1) == index;
            cluster.components = self
                .cards
                .iter()
                .filter(|c| here(c.cluster))
                .map(|c| DashComponent::Gauge(Box::new(c.gauge.clone())))
                .chain(
                    self.lights
                        .iter()
                        .filter(|l| here(l.cluster))
                        .map(|l| DashComponent::Indicator(Box::new(l.indicator.clone()))),
                )
                .collect();
            cluster.extra_attrs.insert("lt_grid".into(), "1".into());
        }
        out
    }
}

/// Whether two settings are the same (the dash types have no equality;
/// their serialised forms do).
fn same<T: serde::Serialize>(a: &T, b: &T) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// A card's kind, set so both the app (`lt_kind`) and other programs (the
/// TS painter nearest to it) read it.
pub fn set_kind(g: &mut GaugeConfig, kind: Kind) {
    g.extra_attrs.insert("lt_kind".into(), kind.key().into());
    g.gauge_painter = match kind {
        Kind::Dial => GaugePainter::RoundGauge,
        Kind::Bar => GaugePainter::HorizontalBarGauge,
        Kind::Number => GaugePainter::BasicReadout,
        Kind::Graph => GaugePainter::LineGraph,
        Kind::Trend => GaugePainter::MultiChannelTrend,
    };
}

pub fn set_tile(g: &mut GaugeConfig, tile: Tile) {
    g.extra_attrs.insert("lt_tile".into(), tile.key().into());
}

#[cfg(test)]
mod tests {
    use super::{set_kind, Layout};
    use crate::dash::model::{kind_of, Kind};
    use libretune_core::dash::{DashComponent, DashFile, GaugeCluster, GaugeConfig};

    fn gauge(id: &str, y: f64) -> DashComponent {
        DashComponent::Gauge(Box::new(GaugeConfig {
            id: id.into(),
            relative_y: y,
            ..GaugeConfig::default()
        }))
    }

    fn ids(l: &Layout) -> Vec<String> {
        l.cards.iter().map(|c| c.gauge.id.clone()).collect()
    }

    fn file() -> DashFile {
        let mut f = DashFile::default();
        f.gauge_cluster.components = vec![
            gauge("b", 0.5),
            DashComponent::Indicator(Box::default()),
            gauge("a", 0.),
        ];
        f.additional_clusters.push(GaugeCluster {
            components: vec![gauge("x", 0.)],
            enabled_condition: Some("hasWideband".into()),
            ..GaugeCluster::default()
        });
        f
    }

    #[test]
    fn moves_undo_and_redo() {
        let mut l = Layout::from_file(&file());
        assert_eq!(ids(&l), ["a", "b", "x"]);
        assert!(!l.changed());
        l.move_card(2, 0);
        assert_eq!(ids(&l), ["x", "a", "b"]);
        let copy = l.duplicate(1).unwrap();
        assert_eq!(ids(&l), ["x", "a", "card_1", "b"]);
        assert_eq!(copy, 2);
        l.remove(0);
        assert_eq!(ids(&l), ["a", "card_1", "b"]);
        assert!(l.undo() && l.undo());
        assert_eq!(ids(&l), ["x", "a", "b"]);
        assert!(l.redo());
        assert_eq!(ids(&l), ["x", "a", "card_1", "b"]);
        // A change drops what could be redone.
        l.move_card(0, 1);
        assert!(!l.can_redo());
    }

    #[test]
    fn setting_the_same_values_is_not_a_step() {
        let mut l = Layout::from_file(&file());
        let same = l.cards[0].gauge.clone();
        l.set(0, same);
        assert!(!l.changed());
        let mut g = l.cards[0].gauge.clone();
        set_kind(&mut g, Kind::Dial);
        l.set(0, g);
        assert!(l.changed());
        assert_eq!(kind_of(&l.cards[0].gauge), Kind::Dial);
    }

    #[test]
    fn saving_keeps_clusters_and_indicators_in_card_order() {
        let f = file();
        let mut l = Layout::from_file(&f);
        l.move_card(1, 0);
        let new = l.add(GaugeConfig::default());
        assert_eq!(l.cards[new].gauge.id, "card_1");
        let out = l.apply(&f);
        let first: Vec<String> = out
            .gauge_cluster
            .components
            .iter()
            .map(|c| match c {
                DashComponent::Gauge(g) => g.id.clone(),
                DashComponent::Indicator(_) => "light".into(),
            })
            .collect();
        assert_eq!(first, ["b", "a", "card_1", "light"]);
        assert_eq!(
            out.gauge_cluster
                .extra_attrs
                .get("lt_grid")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            out.additional_clusters[0].enabled_condition.as_deref(),
            Some("hasWideband")
        );
        assert_eq!(out.additional_clusters[0].components.len(), 1);
        // Read back, the grid keeps the saved order.
        assert_eq!(ids(&Layout::from_file(&out)), ["b", "a", "card_1", "x"]);
    }

    #[test]
    fn typing_is_one_step() {
        let mut l = Layout::from_file(&file());
        for title in ["C", "Co", "Coo"] {
            let mut g = l.cards[0].gauge.clone();
            g.title = title.into();
            l.type_into(0, g);
        }
        assert_eq!(l.cards[0].gauge.title, "Coo");
        assert!(l.undo());
        assert_eq!(l.cards[0].gauge.title, "");
        assert!(!l.can_undo());
    }

    #[test]
    fn lights_share_the_history_and_stay_in_their_cluster() {
        use libretune_core::dash::IndicatorConfig;
        let mut f = file();
        f.additional_clusters[0]
            .components
            .push(DashComponent::Indicator(Box::new(IndicatorConfig {
                id: "fan".into(),
                ..IndicatorConfig::default()
            })));
        let mut l = Layout::from_file(&f);
        assert_eq!(l.lights.len(), 2);
        let fan = l
            .lights
            .iter()
            .position(|x| x.indicator.id == "fan")
            .unwrap();
        assert_eq!(l.lights[fan].cluster, 1);
        let new = l.add_light(IndicatorConfig::default());
        assert_eq!(
            l.lights[new].indicator.id, "card_1",
            "ids don't clash with cards"
        );
        let mut typed = l.lights[new].indicator.clone();
        let was = typed.on_text.clone();
        for t in ["F", "Fan"] {
            typed.on_text = t.into();
            l.type_into_light(new, typed.clone());
        }
        l.remove(0);
        assert!(l.undo(), "the card comes back");
        assert!(l.undo(), "the typing is one step");
        assert_eq!(l.lights[new].indicator.on_text, was);
        assert!(l.undo());
        assert_eq!(l.lights.len(), 2);
        let out = l.apply(&f);
        assert!(out.additional_clusters[0]
            .components
            .iter()
            .any(|c| matches!(c, DashComponent::Indicator(i) if i.id == "fan")));
    }
}
