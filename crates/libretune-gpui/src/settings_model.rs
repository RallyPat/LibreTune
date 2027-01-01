//! What the Settings window holds: its sections, and every setting in them
//! as a searchable topic.

/// The Settings window's sections, in the order its list shows them
/// (`Appearance.dc.html`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Section {
    /// The first in the list, and where Settings opens.
    #[default]
    General,
    Appearance,
    Connection,
    Units,
    Tables,
    Dashboards,
    SoundAlerts,
    DataLogging,
    Assistant,
    Keyboard,
    Language,
    Definitions,
    About,
}

impl Section {
    pub const ALL: [Section; 13] = [
        Section::General,
        Section::Appearance,
        Section::Connection,
        Section::Units,
        Section::Tables,
        Section::Dashboards,
        Section::SoundAlerts,
        Section::DataLogging,
        Section::Assistant,
        Section::Keyboard,
        Section::Language,
        Section::Definitions,
        Section::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Appearance => "Appearance",
            Section::Connection => "Connection",
            Section::Units => "Units",
            Section::Tables => "Tables",
            Section::Dashboards => "Dashboards",
            Section::SoundAlerts => "Sound alerts",
            Section::DataLogging => "Data logging",
            Section::Assistant => "AI Assistant",
            Section::Keyboard => "Keyboard",
            Section::Language => "Language",
            Section::Definitions => "ECU definitions",
            Section::About => "About",
        }
    }

    /// The line under the section's heading.
    pub fn summary(self) -> &'static str {
        match self {
            Section::General => "What opens at startup, the demo ECU, and Discord.",
            Section::Appearance => "Changes apply immediately.",
            Section::Connection => "How LibreTune finds and talks to the ECU.",
            Section::Units => "How values are shown, everywhere in the app.",
            Section::Tables => "How tables and curves show where the engine is.",
            Section::Dashboards => "How the gauges follow the ECU.",
            Section::SoundAlerts => "Hear it when a value passes a gauge's limit.",
            Section::DataLogging => "What gets logged, and where.",
            Section::Assistant => "The assistant that reads your tune, and other AI apps that may.",
            Section::Keyboard => "Every shortcut, and your own.",
            Section::Language => {
                "Menus, the top bar and the status bar, for now. Setting and table names come \
                 from the ECU's definition and stay as written there. Untranslated text shows \
                 in English."
            }
            Section::Definitions => "The INI files LibreTune knows about.",
            Section::About => "Which LibreTune this is, and whether a newer one is out.",
        }
    }
}

/// A setting the window can show today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    About,
    Language,
    Mode,
    Theme,
    Accent,
    Palette,
    TableColours,
    Density,
    TextSize,
    Sidebar,
    StatusBar,
    Shortcuts,
    UnitPreset,
    Temperature,
    Pressure,
    Mixture,
    Speed,
    Fuel,
    YAxis,
    LiveColor,
    TrailColor,
    TrailFade,
    LargeChange,
    LargeAbs,
    LargePercent,
    DashSync,
    DashRate,
    Definitions,
    IncludeFolders,
    Port,
    AutoConnect,
    PacketMode,
    IniTemperature,
    OpenLast,
    AutoUpdate,
    Demo,
    Discord,
    DiscordDetail,
    Traffic,
    AlertsOn,
    AlertVolume,
    AlertChannels,
    RecordStart,
    RecordRate,
    LogChannels,
    LogFolder,
    CsvCopy,
    AskLogName,
    AiUse,
    AiRisk,
    AiProvider,
    AiTier,
    McpOn,
    McpPort,
    McpToken,
    McpCommand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topic {
    pub section: Section,
    pub title: &'static str,
    pub hint: &'static str,
    /// Other words people may search for.
    pub keywords: &'static str,
    pub setting: Setting,
    /// A heading it sits under, within its section ("Discord Rich
    /// Presence"); the topics under one follow each other.
    pub group: Option<&'static str>,
}

impl Topic {
    const fn under(self, group: &'static str) -> Self {
        Topic {
            group: Some(group),
            ..self
        }
    }
}

const fn topic(
    section: Section,
    title: &'static str,
    hint: &'static str,
    keywords: &'static str,
    setting: Setting,
) -> Topic {
    Topic {
        section,
        title,
        hint,
        keywords,
        setting,
        group: None,
    }
}

use Section as S;
use Setting as T;

/// Every setting, in each section's order.
pub const TOPICS: &[Topic] = &[
    topic(
        S::General,
        "Open the last project at startup",
        "Or the demo, if that was open. Off starts at the welcome screen.",
        "launch start recent welcome",
        T::OpenLast,
    ),
    topic(
        S::General,
        "Demo mode",
        "A simulated ECU, for trying things without hardware.",
        "simulator simulated",
        T::Demo,
    ),
    topic(
        S::General,
        "Show on my Discord profile",
        "The project's name and the engine speed, on your Discord status while Discord runs. Anyone who can see your profile sees it; no file paths or ports.",
        "discord rich presence status activity profile",
        T::Discord,
    )
    .under("Discord Rich Presence"),
    topic(
        S::General,
        "What it shows",
        "Modest: the project and the engine speed. Rich adds load, AFR and coolant.",
        "discord detail level rich modest",
        T::DiscordDetail,
    )
    .under("Discord Rich Presence"),
    topic(
        S::About,
        "Version and updates",
        "Which LibreTune this is, and whether a newer one is out.",
        "about version update check new release build licence license github",
        T::About,
    ),
    topic(
        S::About,
        crate::about::AUTO_TITLE,
        crate::about::AUTO_HINT,
        "auto-update automatic update background upgrade new version",
        T::AutoUpdate,
    ),
    topic(
        S::Language,
        "Language",
        "Applies at once, without a restart.",
        "language translation english portugues magyar hungarian portuguese idioma nyelv",
        T::Language,
    ),
    topic(
        S::Appearance,
        "Mode",
        "Night, day, or follow the system.",
        "dark light theme night day system",
        T::Mode,
    ),
    topic(
        S::Appearance,
        "Theme",
        "Each has a night and a day side. Mode picks which one shows.",
        "graphite ink carbon black slate ember orange lager amber cobalt indigo dusk pine green \
         contrast sun colour color blind variant colours colors",
        T::Theme,
    ),
    topic(
        S::Appearance,
        "Accent",
        "One colour that the palette's accent is built from.",
        "colour color seed highlight",
        T::Accent,
    ),
    topic(
        S::Appearance,
        "Generated palette",
        "Every colour below comes from the theme and the accent.",
        "colours colors swatches",
        T::Palette,
    ),
    topic(
        S::Appearance,
        "Table colours",
        "Calm is the theme's own soft colours. Vivid runs from blue for low to red for high.",
        "heatmap heat map ve cells colors rainbow calm vivid 3d",
        T::TableColours,
    ),
    topic(
        S::Appearance,
        "Density",
        "Compact fits about 20 % more table rows on screen.",
        "compact comfortable spacing rows",
        T::Density,
    ),
    topic(
        S::Appearance,
        "Text size",
        "Scales all text. Also ⌘+ and ⌘− (Ctrl on Windows and Linux).",
        "font zoom bigger smaller scale",
        T::TextSize,
    ),
    topic(
        S::Appearance,
        "Sidebar",
        "Which side of the window the menu tree is on. Also in View.",
        "left right layout tree",
        T::Sidebar,
    ),
    topic(
        S::Tables,
        "Y axis",
        "Where a table's first Y bin is: at the top, or at the bottom like a graph.",
        "zero bottom top direction rows flip invert",
        T::YAxis,
    ),
    topic(
        S::Tables,
        "Live cell colour",
        "The ring around the cell (and the point on a curve) the engine is at.",
        "cursor follow highlight color",
        T::LiveColor,
    ),
    topic(
        S::Tables,
        "Trail colour",
        "The line of where the engine has been.",
        "history path color",
        T::TrailColor,
    ),
    topic(
        S::Tables,
        "Trail length",
        "How long each point of the trail stays.",
        "fade seconds history time",
        T::TrailFade,
    ),
    topic(
        S::Tables,
        "Warn on large changes",
        "Say so under the table when a change moves cells a lot, to catch a mistyped amount.",
        "alert large change threshold warning confirm",
        T::LargeChange,
    ),
    topic(
        S::Tables,
        "Large change: by at least",
        "In the table's own units.",
        "alert threshold absolute delta",
        T::LargeAbs,
    ),
    topic(
        S::Tables,
        "Large change: or by at least",
        "Of what the cell was.",
        "alert threshold percent",
        T::LargePercent,
    ),
    topic(
        S::Dashboards,
        "Sync gauge ranges from the INI",
        "When a dashboard opens, its gauges take the INI's ranges and limits. The file keeps its own until you save it.",
        "auto sync range limits ini gauge min max",
        T::DashSync,
    ),
    topic(
        S::Dashboards,
        "Gauge refresh rate",
        "How often the gauges take new values; they glide in between. Lower saves power.",
        "hz fps update rate smooth speed",
        T::DashRate,
    ),
    topic(
        S::SoundAlerts,
        "Play a sound at a limit",
        "Only while the engine runs. It helps you notice, but doesn't protect the engine: set that up in the ECU.",
        "alarm beep warning danger tone audio notify coolant oil pressure knock lean",
        T::AlertsOn,
    ),
    topic(
        S::SoundAlerts,
        "Volume",
        "On top of the computer's own volume.",
        "loud quiet test try sound alarm",
        T::AlertVolume,
    ),
    topic(
        S::SoundAlerts,
        "Channels",
        "The limits come from the ECU's definition. A sensor that isn't fitted stays quiet.",
        "gauge limit warning danger coolant oil pressure battery knock mixture afr lambda alarm",
        T::AlertChannels,
    ),
    topic(
        S::Connection,
        "Port and baud rate",
        "Picked in ECU › Connect…; each project keeps its own.",
        "serial usb com tty speed tcp wifi host",
        T::Port,
    ),
    topic(
        S::Connection,
        "Auto-connect",
        "Connect when this project's ECU is plugged in, and again after it was unplugged.",
        "automatic reconnect plug usb",
        T::AutoConnect,
    ),
    topic(
        S::Connection,
        "Traffic",
        "Bytes and packets a second, each way, while connected.",
        "metrics rx tx bandwidth speed bytes packets",
        T::Traffic,
    ),
    topic(
        S::Connection,
        "Runtime packet mode",
        "How live data is read. Auto uses the fastest the ECU offers. Used at the next connect.",
        "fast comms protocol burst och data mode",
        T::PacketMode,
    ),
    topic(
        S::Appearance,
        "Status bar channels",
        "The live values along the bottom of the window, in this order.",
        "status bar footer channels readouts live values",
        Setting::StatusBar,
    ),
    topic(
        S::Units,
        "Units",
        "Metric or imperial, or pick each one below.",
        "metric imperial us system preset",
        Setting::UnitPreset,
    ),
    topic(
        S::Units,
        "Temperature",
        "Coolant, intake air, oil.",
        "celsius fahrenheit kelvin clt iat",
        Setting::Temperature,
    ),
    topic(
        S::Units,
        "Pressure",
        "Manifold pressure, boost, fuel and oil pressure.",
        "map boost bar psi kpa inhg vacuum",
        Setting::Pressure,
    ),
    topic(
        S::Units,
        "Mixture",
        "Air-fuel ratio, or lambda (1.00 is stoichiometric).",
        "afr lambda o2 wideband ego",
        Setting::Mixture,
    ),
    topic(
        S::Units,
        "Speed",
        "Vehicle speed.",
        "kmh kph mph vss",
        Setting::Speed,
    ),
    topic(
        S::Units,
        "Fuel",
        "Its stoichiometric ratio converts between AFR and lambda.",
        "stoich gasoline petrol e85 ethanol methanol diesel flex",
        Setting::Fuel,
    ),
    topic(
        S::Units,
        "Temperatures in the definition",
        "Some definitions (Speeduino, MegaSquirt) read and write the ECU's temperatures in °C or °F. Kept in the project, which opens again to apply it.",
        "celsius fahrenheit ini definition project ecu",
        Setting::IniTemperature,
    ),
    topic(
        S::DataLogging,
        "How a recording starts",
        "With Start, when the engine runs, or the whole time you're connected. The Log page has it too.",
        "datalog record auto start stop key on off engine connected",
        Setting::RecordStart,
    ),
    topic(
        S::DataLogging,
        "Samples a second",
        "More catch quick changes; fewer keep logs small.",
        "datalog sample rate hz record",
        Setting::RecordRate,
    ),
    topic(
        S::DataLogging,
        "Channels to log",
        "What a recording keeps of what the ECU sends. Kept for this ECU; used from the next recording.",
        "datalog channels fields columns record",
        Setting::LogChannels,
    ),
    topic(
        S::DataLogging,
        "Log folder",
        "Recordings go into the project's datalogs folder, where the Log page, the tables and AutoTune find them.",
        "datalog folder directory path where",
        Setting::LogFolder,
    ),
    topic(
        S::DataLogging,
        "Also save a CSV",
        "When a recording ends, a .csv copy goes into the folder's csv folder, for tools that don't read LibreTune logs (.ltlog).",
        "datalog csv export format mlg megalogviewer spreadsheet excel copy",
        Setting::CsvCopy,
    ),
    topic(
        S::DataLogging,
        "Name each log when it stops",
        "Stopping a recording asks for a name. Off, logs keep their date and time; any log can be renamed from the Log page later.",
        "datalog rename name title prompt ask stop",
        Setting::AskLogName,
    ),
    topic(
        S::Assistant,
        "Use the assistant",
        "It reads the tune and your logs, explains what it sees and proposes changes for you to accept. It never burns.",
        "ai llm assistant chat enable",
        T::AiUse,
    ),
    topic(
        S::Assistant,
        "The risk",
        "An AI can be confidently wrong. A bad fuel or ignition value can damage an engine.",
        "ai risk acknowledge warning",
        T::AiRisk,
    ),
    topic(
        S::Assistant,
        "Provider",
        "Where your questions go: an AI service with your account, or a model on this computer.",
        "ai llm openai anthropic claude chatgpt google gemini ollama lm studio openrouter model api key",
        T::AiProvider,
    ),
    topic(
        S::Assistant,
        "What it may do",
        "Whatever it proposes goes to a review you accept item by item.",
        "ai tier capability permissions",
        T::AiTier,
    ),
    topic(
        S::Assistant,
        "Let other AI apps read this tune",
        "Claude Code, Claude Desktop, editors and other MCP clients on this computer can use the assistant's read tools. They can't change anything. With \"Propose configuration changes\" above, they can also put a Lua script in the editor for you to accept.",
        "ai mcp server claude code agent",
        T::McpOn,
    )
    .under("Other apps (MCP)"),
    topic(
        S::Assistant,
        "Address",
        "Only this computer can connect, on this port.",
        "ai mcp port",
        T::McpPort,
    )
    .under("Other apps (MCP)"),
    topic(
        S::Assistant,
        "Access token",
        "The other app sends it with each request.",
        "ai mcp token bearer",
        T::McpToken,
    )
    .under("Other apps (MCP)"),
    topic(
        S::Assistant,
        "Add it to Claude Code",
        "Run this once in a terminal. Copy puts the token in it.",
        "ai mcp claude code command",
        T::McpCommand,
    )
    .under("Other apps (MCP)"),
    topic(
        S::Keyboard,
        "Shortcuts",
        "Click a shortcut's keys, then press new ones.",
        "hotkeys keys bindings keyboard shortcuts rebind",
        Setting::Shortcuts,
    ),
    topic(
        S::Definitions,
        "Your definitions",
        "The INI files new projects start from. Projects keep their own copy.",
        "ini definition signature import imported remove library download online",
        T::Definitions,
    ),
    topic(
        S::Definitions,
        "INI include folders",
        "Where to look for files an INI includes. Used the next time a definition loads.",
        "include inc folder directory path",
        T::IncludeFolders,
    ),
];

pub fn topics(section: Section) -> impl Iterator<Item = &'static Topic> {
    TOPICS.iter().filter(move |t| t.section == section)
}

/// Topics matching every word of `query` (case-insensitive) in their title,
/// hint, keywords or section name. An empty query matches nothing: the
/// window shows the chosen section instead.
pub fn search(query: &str) -> Vec<&'static Topic> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    TOPICS
        .iter()
        .filter(|t| {
            let text = format!(
                "{} {} {} {}",
                t.title,
                t.hint,
                t.keywords,
                t.section.label()
            )
            .to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(found: &[&Topic]) -> Vec<&'static str> {
        found.iter().map(|t| t.title).collect()
    }

    #[test]
    fn settings_open_at_the_top_of_the_list() {
        assert_eq!(Section::default(), Section::ALL[0]);
    }

    #[test]
    fn every_section_has_settings() {
        for section in Section::ALL {
            assert!(topics(section).next().is_some(), "{section:?} is empty");
        }
    }

    #[test]
    fn search_matches_all_words_anywhere_and_ignores_case() {
        assert!(search("  ").is_empty());
        assert_eq!(titles(&search("DARK")), ["Mode"]);
        assert_eq!(titles(&search("baud")), ["Port and baud rate"]);
        assert_eq!(
            titles(&search("appearance size")),
            ["Text size"],
            "section name counts"
        );
        assert_eq!(
            titles(&search("fahrenheit")),
            ["Temperature", "Temperatures in the definition"]
        );
        assert!(search("left nowhere").is_empty(), "every word must match");
    }
}
