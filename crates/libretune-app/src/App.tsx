import { useState, useEffect, useMemo, useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { AlertTriangle } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { isSafeWebUrl } from "./utils/urlSafety";
import { listen } from "@tauri-apps/api/event";
import { ThemeProvider, useTheme } from "./themes";
import { initializeHotkeyManager } from "./services/hotkeyService";
import { useRealtimeStore } from "./stores/realtimeStore";
import { LANGUAGE_STORAGE_KEY } from "./i18n/languages";
import {
  TunerLayout,
  MenuItem as TunerMenuItem,
  ToolbarItem,
  SidebarNode,
  StatusItem,
  Tab,
  LoggingIndicator,
  type PortDetail,
} from "./components/tuner-ui";
import { SimpleGaugeInfo } from "./components/curves/CurveEditor";
import type { DialogDefinition as RendererDialogDef } from "./components/dialogs/DialogRenderer";
import { HelpTopicData } from "./components/dialogs/HelpViewer";
import { SignatureMismatchInfo } from "./components/dialogs/SignatureMismatchDialog";
import { TuneMismatchInfo } from "./components/dialogs/TuneMismatchDialog";
import { BaseMapResult } from "./components/dialogs/BaseMapDialog";
import { useErrorDialog } from "./components/dialogs/ErrorDetailsDialog";
import LoadAuditDialog from "./components/dialogs/LoadAuditDialog";
import ErrorBoundary from "./components/common/ErrorBoundary";
import { DialogOverlays } from "./components/DialogOverlays";
import { checkForUpdateQuietly } from "./components/tuner-ui/dialogs/UpdateSection";
import { useBackendEventListeners } from "./hooks/useBackendEventListeners";
import { useRealtimeStream } from "./hooks/useRealtimeStream";
import { useTabPopout } from "./hooks/useTabPopout";
import { useIniDefaultsLoader } from "./hooks/useIniDefaultsLoader";
import { useTableCurveRefresh } from "./hooks/useTableCurveRefresh";
import { useGlobalShortcuts } from "./hooks/useGlobalShortcuts";
import { useEcuEventListeners } from "./hooks/useEcuEventListeners";
import { useTableAccentColorVars } from "./utils/useTableOrientation";
import { initRenderSettings } from "./components/gauges/renderSettings";
import { useAutoConnect, type ConnectOptions } from "./hooks/useAutoConnect";
import { useReconnectHandler } from "./hooks/useReconnectHandler";
import { useTuneModified } from "./hooks/useTuneModified";
import {
  resolvePreferredPort,
  type ConnectionPhase,
} from "./utils/connectionWorkflow";
import { PinConfig } from "./components/hardware/PortEditor";
import { useLoading } from "./contexts/LoadingContext";
import { useToast } from "./contexts/ToastContext";
import { formatError } from "./utils/formatError";
import { buildSidebarItems } from "./utils/buildSidebarItems";
import { TabContentRouter } from "./components/TabContentRouter";
import { useNativeMacMenu } from "./menus/useNativeMacMenu";
import { buildMenuItems } from "./menus/buildMenuItems";
import { buildToolbarItems } from "./menus/buildToolbarItems";
import { openTargetImpl } from "./services/openTarget";
import {
  type ConnectionStatus,
  type ConnectResult,
  type SyncResult,
  type SyncStatus,
  type CurrentProject,
  type IniCapabilities,
  type ProjectInfo,
  type IniEntry,
  type BackendTableData,
  type BackendCurveData,
  type ChannelInfo,
  type BackendMenu,
  type ProtocolDefaults,
  type TabContent,
  toTunerTableData,
  toCurveData,
} from "./types/app";
import "./styles";

/**
 * Root application component.
 *
 * `AppContent` is the orchestrator that wires together ~20 hooks and holds the
 * top-level state that other components read via props/contexts. The bulk of
 * the file is organized as:
 *
 *   1. State declarations (project, connection, menus, tabs, dialogs...).
 *   2. Effects that react to connection/definition changes.
 *   3. Action handlers (connect, save/load/burn, tab open/close...).
 *   4. Render tree (layout + overlays).
 *
 * # Connection lifecycle (the central state machine)
 *
 * Connection status lives in `status: ConnectionStatus` and drives most of the
 * app. The meaningful phases are encoded across `status.state` and
 * `status.has_definition`:
 *   - No project loaded → nothing to connect to; tabs/menus empty.
 *   - Project loaded, disconnected → user (or auto-connect) picks a port.
 *   - Connecting → handshake in flight (see `useAutoConnect`/`useReconnectHandler`).
 *   - Connected + has_definition → INI matched the ECU; menus, tables, and the
 *     realtime stream can all come up.
 *   - Connected + signature mismatch → INI doesn't match the ECU; the mismatch
 *     dialog is shown and table/menu loading is skipped.
 *
 * # Effect ordering
 *
 * The realtime stream hook (`useRealtimeStream`) and the menu/table loaders all
 * gate on `status` / `status.has_definition` so they only run once an INI is
 * matched. Several effects were extracted to hooks to keep this file readable;
 * see those hooks for their internal rationale. The realtime listener itself
 * is intentionally registered once at module level (NOT in an effect) to dodge
 * a StrictMode double-invoke race — see the comment near `useRealtimeStream`.
 */
/** Reported by `get_temperature_units_status`. */
interface UnitsStatus {
  needsChoice: boolean;
  celsius: boolean;
  source: string;
  iniUsesCelsius: boolean;
}

/** One row of `get_serial_ports_detailed`. */
interface SerialPortEntry {
  name: string;
  kind: PortDetail["kind"];
  manufacturer?: string | null;
  product?: string | null;
}

/**
 * Enumerate serial ports once and split the result into the two forms the UI
 * needs: bare names (for the preferred-port logic and every existing caller)
 * and per-port transport metadata (for labels in the picker).
 *
 * If the detailed lookup is unavailable the names still come back, so port
 * selection keeps working and only the labels are lost.
 */
async function fetchSerialPorts(): Promise<{ names: string[]; details: Record<string, PortDetail> }> {
  try {
    const entries = await invoke<SerialPortEntry[]>("get_serial_ports_detailed");
    const details: Record<string, PortDetail> = {};
    for (const e of entries) {
      details[e.name] = { kind: e.kind, manufacturer: e.manufacturer, product: e.product };
    }
    return { names: entries.map((e) => e.name), details };
  } catch {
    const names = await invoke<string[]>("get_serial_ports");
    return { names, details: {} };
  }
}

function AppContent() {
  const { theme, setTheme } = useTheme();
  const { t } = useTranslation('menu');
  // Toolbar tooltips live in the `common` namespace; keep a separate bound
  // t-function rather than switching the menu hook to an array namespace
  // (which would change unqualified-key resolution for menu.* calls).
  const { t: tCommon } = useTranslation('common');
  const { showLoading, hideLoading } = useLoading();
  const { showToast } = useToast();
  const { isOpen: errorDialogOpen, errorInfo, showError, hideError } = useErrorDialog();

  // Startup update check: one non-blocking request, one toast if a newer
  // signed release exists. Install happens from Help → About LibreTune.
  useEffect(() => {
    let active = true;
    void checkForUpdateQuietly().then((version) => {
      if (active && version) {
        showToast(`LibreTune ${version} is available — Help → About LibreTune to install.`, "info", 10000);
      }
    });
    return () => {
      active = false;
    };
  }, [showToast]);

  // Project state
  const [currentProject, setCurrentProject] = useState<CurrentProject | null>(null);
  // Temperature units: an INI picks Celsius through `#if CELSIUS`, and a
  // project that declares nothing silently takes the Fahrenheit arm. Ask once,
  // and only when the INI actually branches on it.
  const [unitsPrompt, setUnitsPrompt] = useState<UnitsStatus | null>(null);
  const [unitsBusy, setUnitsBusy] = useState(false);

  // Hooked to the project rather than to each open call: there are two places a
  // project can be opened (restore-on-launch and the picker) and adding a third
  // should not mean remembering to ask again.
  useEffect(() => {
    if (!currentProject) return;
    let cancelled = false;
    (async () => {
      try {
        const status = await invoke<UnitsStatus>('get_temperature_units_status');
        if (!cancelled && status.needsChoice) setUnitsPrompt(status);
      } catch {
        // A project without a parsed definition yet is not an error worth
        // interrupting anyone over; the question keeps until next open.
      }
    })();
    return () => { cancelled = true; };
  }, [currentProject]);

  const chooseTemperatureUnits = useCallback(async (celsius: boolean) => {
    setUnitsBusy(true);
    try {
      await invoke('set_temperature_units', { celsius });
      setUnitsPrompt(null);
      // Symbols are resolved during parsing, so the definition in memory still
      // holds the old answer. Reopen to apply it rather than leaving the app
      // showing one unit and reporting another.
      const path = currentProject?.path;
      if (path) {
        const reopened = await invoke<CurrentProject>('open_project', { path });
        setCurrentProject(reopened);
      }
    } catch (e) {
      console.error('Failed to save temperature units:', e);
    } finally {
      setUnitsBusy(false);
    }
  }, [currentProject]);
  const { tuneModified, refreshTuneModified } = useTuneModified(!!currentProject);
  const [availableProjects, setAvailableProjects] = useState<ProjectInfo[]>([]);
  const [repositoryInis, setRepositoryInis] = useState<IniEntry[]>([]);
  const [newProjectDialogOpen, setNewProjectDialogOpen] = useState(false);
  const [onlineIniDialogOpen, setOnlineIniDialogOpen] = useState(false);
  const [connectEcuWizardOpen, setConnectEcuWizardOpen] = useState(false);

  // Refresh the repository INI list whenever the New Project dialog or the
  // Connect-ECU wizard opens. Removing a definition in Settings updates only
  // the dialog's local copy, so without this the INI pickers would still show
  // deleted INIs.
  useEffect(() => {
    if (!newProjectDialogOpen && !connectEcuWizardOpen) return;
    invoke<IniEntry[]>("list_repository_inis")
      .then(setRepositoryInis)
      .catch(() => {});
  }, [newProjectDialogOpen, connectEcuWizardOpen]);
  const [baseMapDialogOpen, setBaseMapDialogOpen] = useState(false);
  const [afrCalibrationOpen, setAfrCalibrationOpen] = useState(false);
  const [tempCalibrationOpen, setTempCalibrationOpen] = useState(false);
  const [tpsCalibrationOpen, setTpsCalibrationOpen] = useState(false);

  // Connection state
  const [status, setStatus] = useState<ConnectionStatus>({
    state: "Disconnected",
    signature: null,
    has_definition: false,
  });
  const [ecuType, setEcuType] = useState<string>("Unknown");
  const [ports, setPorts] = useState<string[]>([]);
  /** Transport per port name, for labels in the connection picker. */
  const [portDetails, setPortDetails] = useState<Record<string, PortDetail>>({});
  const [selectedPort, setSelectedPort] = useState("");
  const [lastSerialPort, setLastSerialPort] = useState<string | null>(null);
  const [baudRate, setBaudRate] = useState(115200);
  const [timeoutMs, setTimeoutMs] = useState(2000);
  const [connectionType, setConnectionType] = useState<'Serial' | 'Tcp'>("Serial");
  const [tcpHost, setTcpHost] = useState("localhost");
  const [tcpPort, setTcpPort] = useState(29001);

  // INI-derived defaults
  const [iniDefaults, setIniDefaults] = useState<ProtocolDefaults | null>(null);
  const [iniCapabilities, setIniCapabilities] = useState<IniCapabilities | null>(null);
  const [baudUserSet, setBaudUserSet] = useState(false);
  const [timeoutUserSet, setTimeoutUserSet] = useState(false);

  const [portEditorAssignments, setPortEditorAssignments] = useState<Record<string, PinConfig[]>>({});

  // Runtime packet mode defaults
  const [defaultRuntimePacketMode, setDefaultRuntimePacketMode] = useState<'Auto'|'ForceBurst'|'ForceOCH'|'Disabled'>('Auto');
  const [connectionRuntimePacketMode, setConnectionRuntimePacketMode] = useState<'Auto'|'ForceBurst'|'ForceOCH'|'Disabled'>('Auto');

  // Wrappers that mark user-changed state
  const handleBaudChange = (b: number) => { setBaudRate(b); setBaudUserSet(true); };
  const handleTimeoutChange = (t: number) => { setTimeoutMs(t); setTimeoutUserSet(true); };

  const applyIniDefaults = () => {
    if (!iniDefaults) return;
    if (iniDefaults.default_baud_rate && iniDefaults.default_baud_rate !== 0) {
      setBaudRate(iniDefaults.default_baud_rate);
      setBaudUserSet(true);
    }
    if (iniDefaults.timeout_ms && iniDefaults.timeout_ms !== 0) {
      setTimeoutMs(iniDefaults.timeout_ms);
      setTimeoutUserSet(true);
    }
  };

  // Menu/tree state
  const [backendMenus, setBackendMenus] = useState<BackendMenu[]>([]);
  const [constantValues, setConstantValues] = useState<Record<string, number>>({});
  const [searchIndex, setSearchIndex] = useState<Record<string, string[]>>({});

  // Status bar channel configuration - fetched from INI FrontPage or defaults
  const [statusBarChannels, setStatusBarChannels] = useState<string[]>([]);
  const [channelInfoMap, setChannelInfoMap] = useState<Record<string, ChannelInfo>>({});

  // INI-driven protocol defaults / channels / capabilities loader.
  useIniDefaultsLoader({
    status,
    baudUserSet,
    baudRate,
    setBaudRate,
    timeoutUserSet,
    timeoutMs,
    setTimeoutMs,
    setIniDefaults,
    setStatusBarChannels,
    setChannelInfoMap,
    setIniCapabilities,
  });

  // Realtime data - now managed by Zustand store for efficient per-channel subscriptions
  // Components use useChannelValue() or useChannels() hooks to subscribe to specific channels
  // NOTE: App.tsx does NOT subscribe to realtime channels — the StatusBar handles its own
  // subscriptions via individual RealtimeChannelCell components to avoid re-rendering
  // this 3500-line component at 20 Hz.
  const [isLogging, setIsLogging] = useState(false);
  const [logDuration, setLogDuration] = useState("");

  // Tabs state - starts empty when no project is loaded
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [tabContents, setTabContents] = useState<Record<string, TabContent>>({});

  // Sidebar state
  const [sidebarVisible, setSidebarVisible] = useState(true);
  // Whether ECU-derived (INI) tuning menus appear in the top menu bar.
  // When off, they remain available in the sidebar.
  const [showEcuMenusInMenubar, setShowEcuMenusInMenubar] = useState(true);

  // Gate: don't persist UI state until after the initial restore from
  // settings has completed. Without this, the persist effects fire on first
  // render with the default values (sidebar=true, agent=false) and overwrite
  // the saved values before the async restore runs.
  const uiStateRestored = useRef(false);

  // Dialog state
  const [saveDialogOpen, setSaveDialogOpen] = useState(false);
  const [loadDialogOpen, setLoadDialogOpen] = useState(false);
  const [burnDialogOpen, setBurnDialogOpen] = useState(false);
  const [firmwareUpdateDialogOpen, setFirmwareUpdateDialogOpen] = useState(false);
  const [newTuneDialogOpen, setNewTuneDialogOpen] = useState(false);
  const [settingsDialogOpen, setSettingsDialogOpen] = useState(false);
  const [mathChannelsDialogOpen, setMathChannelsDialogOpen] = useState(false);
  const [afrDelayTestOpen, setAfrDelayTestOpen] = useState(false);
  const [aboutDialogOpen, setAboutDialogOpen] = useState(false);
  const [connectionDialogOpen, setConnectionDialogOpen] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [syncProgress, setSyncProgress] = useState<{ current: number; total: number; percent: number } | null>(null);
  const [helpTopic, setHelpTopic] = useState<HelpTopicData | null>(null);
  const [userManualOpen, setUserManualOpen] = useState(false);
  const [userManualSection, setUserManualSection] = useState<string | undefined>(undefined);
  
  // Signature mismatch dialog state
  const [signatureMismatchOpen, setSignatureMismatchOpen] = useState(false);
  const [signatureMismatchInfo, setSignatureMismatchInfo] = useState<SignatureMismatchInfo | null>(null);
  
  // Tune mismatch dialog state
  const [tuneMismatchOpen, setTuneMismatchOpen] = useState(false);
  const [tuneMismatchInfo, setTuneMismatchInfo] = useState<TuneMismatchInfo | null>(null);

  // Table comparison dialog state
  const [tableComparisonOpen, setTableComparisonOpen] = useState(false);
  
  // Performance calculator dialog state
  const [performanceDialogOpen, setPerformanceDialogOpen] = useState(false);
  
  // Restore points dialog state
  const [restorePointsOpen, setRestorePointsOpen] = useState(false);
  
  // Tune history panel state (git versioning)
  const [tuneHistoryOpen, setTuneHistoryOpen] = useState(false);
  
  // Import project wizard state
  const [importProjectOpen, setImportProjectOpen] = useState(false);
  
  // Migration report dialog state (shown when loading a tune from different INI version)
  const [migrationReportOpen, setMigrationReportOpen] = useState(false);
  
  // Tune file diff dialog state (cross-file comparison + merge)
  const [tuneFileDiffOpen, setTuneFileDiffOpen] = useState(false);
  
  // Dyno overlay dialog state
  const [dynoOverlayOpen, setDynoOverlayOpen] = useState(false);
  
  // WASM Plugin panel state
  const [pluginPanelOpen, setPluginPanelOpen] = useState(false);

  // AI assistant side panel state (right-hand, non-modal). Toggle controls
  // docked visibility; popping out hides the docked panel.
  const [agentPanelVisible, setAgentPanelVisible] = useState(false);

  // Pop the AI assistant out into its own window (mirrors the tab pop-out
  // pattern in hooks/useTabPopout.ts). Uses hash routing handled by
  // PopOutWindow.tsx + a localStorage handoff.
  const handleAgentPopOut = useCallback(async () => {
    const tabId = `agent-assistant`;
    const storageKey = `popout-${tabId}`;
    try {
      localStorage.setItem(storageKey, JSON.stringify({ data: null }));
      const { WebviewWindow } = await import('@tauri-apps/api/webviewWindow');
      const currentOrigin = window.location.origin;
      const url = `${currentOrigin}/#/popout?tabId=${encodeURIComponent(tabId)}&type=agent&title=${encodeURIComponent('AI Assistant')}`;
      const label = `popout-${tabId}`;
      await new WebviewWindow(label, {
        url,
        title: 'AI Assistant',
        width: 460,
        height: 720,
        center: true,
        decorations: true,
        devtools: true,
      });
      // Hide the docked panel once popped out.
      setAgentPanelVisible(false);
    } catch (e) {
      console.error('[AgentPopOut] failed:', e);
    }
  }, []);

  // Sync status tracking (for partial sync warning)
  const [syncStatus, setSyncStatus] = useState<SyncStatus | null>(null);

  // Onboarding state
  const [onboardingOpen, setOnboardingOpen] = useState(false);

  // Settings state
  const [unitsSystem, setUnitsSystem] = useState<'metric'|'imperial'>('metric');
  const [autoBurnOnClose, setAutoBurnOnClose] = useState(false);
  // Legacy dashboard settings (removed with TabbedDashboard, may be re-added later)
  // const [indicatorColumnCount, setIndicatorColumnCount] = useState<number | 'auto'>('auto');
  // const [indicatorFillEmpty, setIndicatorFillEmpty] = useState(false);
  // const [indicatorTextFit, setIndicatorTextFit] = useState<'scale' | 'wrap'>('scale');

  // Tauri check
  const isTauri = Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__);

  // Persist UI layout state to settings so it's restored on next launch.
  // Gated on uiStateRestored so the initial defaults don't overwrite saved
  // values before the async restore completes.
  useEffect(() => {
    if (!uiStateRestored.current) return;
    void invoke('update_setting', { key: 'sidebar_visible', value: String(sidebarVisible) }).catch(() => {});
  }, [sidebarVisible]);
  useEffect(() => {
    if (!uiStateRestored.current) return;
    void invoke('update_setting', { key: 'show_ecu_menus_in_menubar', value: String(showEcuMenusInMenubar) }).catch(() => {});
  }, [showEcuMenusInMenubar]);
  useEffect(() => {
    if (!uiStateRestored.current) return;
    void invoke('update_setting', { key: 'agent_panel_visible', value: String(agentPanelVisible) }).catch(() => {});
  }, [agentPanelVisible]);

  // Check if running in Tauri
  useEffect(() => {
    if (!isTauri) {
      console.warn("Running in browser mode. Use `npm run tauri dev` for full functionality.");
    }
    // Expose debug helper to browser console
    (window as any).__libretune_debug = async () => {
      try {
        const result = await invoke<string>('debug_single_realtime_read');
        console.log('[DEBUG] Single realtime read result:\n' + result);
        return result;
      } catch (e) {
        console.error('[DEBUG] debug_single_realtime_read failed:', e);
        return e;
      }
    };
  }, [isTauri]);

  // Initial data fetch - initialize INI repository and check for existing project
  useEffect(() => {
    if (isTauri) {
      initializeApp();
      const statusInterval = setInterval(checkStatus, 1000);
      return () => clearInterval(statusInterval);
    }
  }, [isTauri]);

  // Keep the online INI listing cache fresh in the background. The TTL is
  // enforced backend-side (24h — rusEFI/epicEFI publish daily bundles); this
  // timer just polls `refresh_online_inis_if_stale`, which is a no-op while
  // the cache is fresh and only hits the network once it has expired. That
  // keeps the "Search for INI Online" dialog and the connect-wizard auto-match
  // instant instead of paying a full multi-source scan on open.
  useEffect(() => {
    if (!isTauri) return;
    const ONLINE_INI_REFRESH_CHECK_MS = 30 * 60 * 1000; // 30 min
    const tick = () => {
      invoke("refresh_online_inis_if_stale").catch((e) => {
        console.warn("Background online-INI refresh failed:", e);
      });
    };
    const interval = setInterval(tick, ONLINE_INI_REFRESH_CHECK_MS);
    return () => clearInterval(interval);
  }, [isTauri]);

  // Update window title with project name
  // Persist active tab state
  // Listen for reconnect:request, ini:changed, demo:changed events
  // (all extracted to a dedicated hook below).

  async function initializeApp() {
    showLoading("Initializing LibreTune...");
    try {
      // Initialize INI repository
      await invoke("init_ini_repository");
      
      // Load repository INIs
      const inis = await invoke<IniEntry[]>("list_repository_inis");
      setRepositoryInis(inis);
      
      // Load available projects
      const projects = await invoke<ProjectInfo[]>("list_projects");
      setAvailableProjects(projects);
      
      // Load settings
      let settings: any = {};
      try {
        settings = await invoke("get_settings");
        if (settings.units_system) setUnitsSystem(settings.units_system as 'metric' | 'imperial');
        if (settings.auto_burn_on_close !== undefined) setAutoBurnOnClose(settings.auto_burn_on_close);
        if (settings.status_bar_channels) setStatusBarChannels(settings.status_bar_channels);
        if (settings.last_serial_port) setLastSerialPort(settings.last_serial_port);
        // Restore UI layout state.
        if (settings.sidebar_visible !== undefined) setSidebarVisible(!!settings.sidebar_visible);
        if (settings.show_ecu_menus_in_menubar !== undefined) setShowEcuMenusInMenubar(!!settings.show_ecu_menus_in_menubar);
        if (settings.agent_panel_visible !== undefined) setAgentPanelVisible(!!settings.agent_panel_visible);
        // Mark restore complete so the persist effects can start saving.
        uiStateRestored.current = true;
        // Honor saved UI language preference (mirror to localStorage so the
        // i18n LanguageDetector picks it up on next app start, and switch live now).
        if (settings.language && typeof settings.language === 'string') {
          try {
            const stored = localStorage.getItem(LANGUAGE_STORAGE_KEY);
            if (stored !== settings.language) {
              localStorage.setItem(LANGUAGE_STORAGE_KEY, settings.language);
            }
          } catch { /* ignore */ }
          // Lazy-load the i18n instance to avoid pulling i18next into the
          // initial app bundle path.
          void import('./i18n').then(({ default: i18n }) => {
            if (i18n.language !== settings.language) {
              void i18n.changeLanguage(settings.language);
            }
          });
        }
      } catch (e) {
        console.warn("Failed to load settings:", e);
        // Even if settings load failed, let persistence start so future
        // changes are saved.
        uiStateRestored.current = true;
      }
      
      // Load custom hotkey bindings
      try {
        await initializeHotkeyManager();
      } catch (e) {
        console.warn("Failed to load hotkey bindings:", e);
      }
      
      // Check if onboarding has been completed
      try {
        const onboardingCompleted = await invoke<boolean>("is_onboarding_completed");
        if (!onboardingCompleted) {
          setOnboardingOpen(true);
        }
      } catch (e) {
        console.warn("Failed to check onboarding status:", e);
        // If we can't check, show onboarding (safer default)
        setOnboardingOpen(true);
      }
      
      // Check if there's already a project open (backend memory)
      let project = await invoke<CurrentProject | null>("get_current_project");

      // If no project in memory, try restoring last opened project from settings
      if (!project && settings.last_project_path) {
        try {
          console.log("Restoring last project:", settings.last_project_path);
          project = await invoke<CurrentProject>("open_project", { path: settings.last_project_path });
        } catch (e) {
          console.warn("Failed to restore last project:", e);
        }
      }
      
      if (project) {
        setCurrentProject(project);
        if (project.connection.baud_rate) {
          setBaudRate(project.connection.baud_rate);
        }
        const initial = await fetchSerialPorts();
        const initialPorts = initial.names;
        setPorts(initialPorts);
        setPortDetails(initial.details);
        const preferred = resolvePreferredPort({
          projectPort: project.connection.port,
          lastSerialPort: settings.last_serial_port ?? null,
          availablePorts: initialPorts,
          currentSelected: project.connection.port ?? undefined,
        });
        if (preferred) {
          setSelectedPort(preferred);
        }
        try {
          // Fetch menus for the project
          const values = await fetchConstants();
          await fetchMenuTree(values);
          
          let restored = false;
          // Dashboard base is always needed
          const dashTab = { id: "dashboard", title: "Dashboard", icon: "dashboard", closable: false };

          if (settings.last_active_tab && settings.last_active_tab !== "dashboard") {
             const tabId = settings.last_active_tab;
             
             // Define known tools mapping for quick persistence restoration
             const TOOLS: Record<string, { title: string, icon: string, type: TabContent['type'] }> = {
               "console": { title: "ECU Console", icon: "terminal", type: "console" },
               "datalog": { title: "Data Logging", icon: "datalog", type: "datalog" },
               "datalog-viewer": { title: "Datalog Viewer", icon: "autotune", type: "datalog-viewer" },
               "autotune": { title: "AutoTune", icon: "autotune", type: "autotune" },
               "tooth-logger": { title: "Tooth Logger", icon: "scope", type: "tooth-logger" },
               "composite-logger": { title: "Composite Logger", icon: "scope", type: "composite-logger" },
               "trigger-scope": { title: "Trigger Oscilloscope", icon: "scope", type: "trigger-scope" },
               "och-status": { title: "Output Channel Status", icon: "dashboard", type: "och-status" },
               "slcan": { title: "CAN Traffic", icon: "scope", type: "slcan" },
               "lua-console": { title: "Lua Console", icon: "terminal", type: "lua-console" },
               "settings": { title: "Settings", icon: "settings", type: "settings" },
             };

             try {
                if (TOOLS[tabId]) {
                   // Case 1: Known Tool request
                   const tool = TOOLS[tabId];
                   console.log(`Restoring tool tab: ${tabId}`);
                   setTabs([dashTab, { id: tabId, title: tool.title, icon: tool.icon }]);
                   setTabContents({ 
                     dashboard: { type: "dashboard" },
                     [tabId]: { type: tool.type, data: tabId === "autotune" ? "" : undefined }
                   });
                   setActiveTabId(tabId);
                   restored = true;
                } else {
                   // Case 2: Content (Table, Curve, Dialog, PortEditor)
                   // Remove "table:" prefix if present (legacy support)
                   const targetName = tabId.startsWith("table:") ? tabId.replace("table:", "") : tabId;
                   console.log(`Restoring content tab: ${targetName}`);

                   // Strategy: Try Table -> Curve -> Dialog -> PortEditor
                   try {
                     // 1. Try Table
                     const data = await invoke<BackendTableData>("get_table_data", { tableName: targetName });
                     const tableData = toTunerTableData(data);
                     
                     setTabs([dashTab, { id: targetName, title: data.title || targetName, icon: "table" }]);
                     setTabContents({ 
                       dashboard: { type: "dashboard" },
                       [targetName]: { type: "table", data: tableData }
                     });
                     setActiveTabId(targetName);
                     restored = true;
                   } catch {
                     // 2. Try Curve
                     try {
                       const data = await invoke<BackendCurveData>("get_curve_data", { curveName: targetName });
                       const curveData = toCurveData(data);
                       let gaugeInfo: SimpleGaugeInfo | null = null;
                       if (data.gauge) {
                         try {
                           gaugeInfo = await invoke<SimpleGaugeInfo>("get_gauge_config", { gaugeName: data.gauge });
                         } catch (e) { console.warn("Gauge load failed", e); }
                       }
                       
                       setTabs([dashTab, { id: targetName, title: data.title || targetName, icon: "curve" }]);
                       setTabContents({ 
                         dashboard: { type: "dashboard" },
                         [targetName]: { type: "curve", data: curveData, gauge: gaugeInfo }
                       });
                       setActiveTabId(targetName);
                       restored = true;
                     } catch {
                       // 3. Try Dialog
                       try {
                         const def = await invoke<RendererDialogDef>("get_dialog_definition", { name: targetName });
                         setTabs([dashTab, { id: targetName, title: def.title || targetName, icon: "dialog" }]);
                         setTabContents({ 
                           dashboard: { type: "dashboard" },
                           [targetName]: { type: "dialog", data: def }
                         });
                         setActiveTabId(targetName);
                         restored = true;
                       } catch {
                          // 4. Try PortEditor
                          try {
                            const portEditor = await invoke<{ name: string; label: string }>("get_port_editor", { name: targetName });
                            const assignments = await invoke("get_port_editor_assignments", { name: portEditor.name }).catch(() => []);
                            setPortEditorAssignments(prev => ({ ...prev, [portEditor.name]: assignments as any }));

                            setTabs([dashTab, { id: targetName, title: portEditor.label || targetName, icon: "dialog" }]);
                            setTabContents({ 
                              dashboard: { type: "dashboard" },
                              [targetName]: { type: "portEditor", data: portEditor }
                            });
                            setActiveTabId(targetName);
                            restored = true;
                          } catch {
                            console.warn(`Could not restore tab '${tabId}' - content not found.`);
                          }
                       }
                     }
                   }
                }
             } catch (restoreErr) {
                console.warn("Failed to restore tab:", restoreErr);
             }
          }

          if (!restored) {
            setTabs([dashTab]);
            setTabContents({ dashboard: { type: "dashboard" } });
            setActiveTabId("dashboard");
          }
        } catch (menuError) {
          console.error("Failed to load menus:", menuError);
          showToast("Menu loading failed. Some features may be unavailable.", "warning");
        }
      }
      
      // Refresh serial ports — prefer the project's last successful port
      const listed = await fetchSerialPorts();
      const p = listed.names;
      setPorts(p);
      setPortDetails(listed.details);
      const rememberedPort = project?.connection.port;
      if (rememberedPort && p.includes(rememberedPort)) {
        setSelectedPort(rememberedPort);
      } else if (p.length > 0 && !rememberedPort && !selectedPort) {
        setSelectedPort(p[0]);
      }
    } catch (e) {
      console.error("Failed to initialize app:", e);
      showToast("Failed to initialize application: " + e, "error");
    } finally {
      hideLoading();
    }
  }

  // Backend event listeners (signature:mismatch, tune:migration_needed,
  // definition:loaded, tune:mismatch) extracted to a dedicated hook.
  useBackendEventListeners({
    setSignatureMismatchInfo,
    setSignatureMismatchOpen,
    setMigrationReportOpen,
    setTuneMismatchInfo,
    setTuneMismatchOpen,
    checkStatus,
  });

  // Listen for frontend reconnect requests (dispatched by e.g., controller command flow)
  // Extracted to useEcuEventListeners hook below.

  // Refresh table/curve data on tune:loaded events and tab activation (extracted to hook).
  useTableCurveRefresh({ tabs, tabContents, setTabContents, activeTabId });

  // Realtime streaming - updates go directly to Zustand store (no React state change cascade)
  //
  // Architecture: The Tauri event listener is registered ONCE at module level
  // (ensureRealtimeListener) and never unregistered. This eliminates all race
  // conditions that plagued the previous approach where listen()/unlisten() was
  // done inside useEffect — React 18 StrictMode's mount→cleanup→mount cycle
  // caused two concurrent stop_realtime_stream IPC calls that non-deterministically
  // killed the freshly started stream.
  //
  // The effect's only job is to start the backend stream (which always replaces any
  // existing task) and clear channels on cleanup.
  // Realtime ECU data stream lifecycle (extracted to hook).
  useRealtimeStream(status, fetchRealtimeData);

  // Track logging status from the BACKEND as the single source of truth, so the
  // indicator is correct from any view and regardless of whether recording was
  // started from the toolbar or the Data Logging view. (Previously this only
  // polled once already logging, so a recording started elsewhere -- or still
  // running after you navigated away -- showed as "Not Logging".)
  useEffect(() => {
    if (status.state !== 'Connected') {
      setIsLogging(false);
      // ECU is offline: end logging so the log file is finalized and never
      // grows with post-disconnect junk (which would waste space and risk a
      // corrupt/misleading log). We only log while online; reconnecting starts
      // a fresh recording. stop_logging is idempotent, so this is a no-op if
      // nothing was recording.
      invoke('stop_logging').catch(() => {});
      return;
    }
    const poll = async () => {
      try {
        const st = await invoke<{ is_recording: boolean; entry_count: number; duration_ms: number }>('get_logging_status');
        setIsLogging(st.is_recording);
        const seconds = Math.floor(st.duration_ms / 1000);
        setLogDuration(`${Math.floor(seconds / 60)}:${(seconds % 60).toString().padStart(2, '0')}`);
      } catch {
        // no logger / not ready yet
      }
    };
    poll();
    const interval = setInterval(poll, 1000);
    return () => clearInterval(interval);
  }, [status.state]);

  // Load menus when definition is loaded.
  // Gated on has_definition (not just connection) because the menu tree is
  // built from the INI definition, and on a signature mismatch we deliberately
  // keep the old UI rather than rebuilding against a non-matching INI.
  // Constants are fetched first because some menu entries' labels/visibility
  // depend on constant values, so they must be in hand before building the tree.
  useEffect(() => {
    if (status.has_definition) {
      fetchConstants().then((values) => {
        fetchMenuTree(values);
      });
    }
  }, [status.has_definition]);

  // Listen for demo mode or definition changes and refresh UI accordingly
  // Extracted to useEcuEventListeners hook below.

  // Global keyboard shortcuts (extracted to hook).
  // User-configured cursor/trail colors → root CSS vars
  useTableAccentColorVars();

  // Dashboard render settings (refresh-rate cap, right-aligned values) —
  // imperative module read by the gauge rAF loop; keeps itself in sync with
  // the `settings:changed` event (issue #82).
  useEffect(() => {
    void initRenderSettings();
  }, []);

  // App-level event listeners: window title, active-tab persistence,
  // reconnect:request, ini:changed, demo:changed (extracted to hook).
  useEcuEventListeners({
    isTauri,
    status,
    currentProject,
    activeTabId,
    doSync,
    checkStatus,
    fetchConstants,
    fetchMenuTree,
    showLoading,
    hideLoading,
  });

  const autoConnectPhase = useAutoConnect({
    currentProject,
    lastSerialPort,
    status,
    connecting,
    syncing,
    connect,
  });

  useReconnectHandler({
    connecting,
    syncing,
    status,
    projectPort: currentProject?.connection.port ?? null,
    lastSerialPort,
    connect,
    showToast,
  });

  // API functions
  async function checkStatus() {
    try {
      const s = await invoke<ConnectionStatus>("get_connection_status");
      setStatus(s);
      
      // Also fetch ECU type if connected
      if (s.state === "Connected") {
        try {
          const type = await invoke<string>("get_ecu_type");
          setEcuType(type);
        } catch (err) {
          console.warn("Failed to get ECU type:", err);
          setEcuType("Unknown");
        }
      } else {
        setEcuType("Unknown");
      }
    } catch (e) {
      console.error(e);
    }
  }

  async function fetchRealtimeData() {
    try {
      const data = await invoke<Record<string, number>>("get_realtime_data");
      useRealtimeStore.getState().updateChannels(data);
    } catch (e) {
      console.error(e);
    }
  }

  async function fetchConstants() {
    try {
      const vals = await invoke<Record<string, number>>("get_all_constant_values");
      setConstantValues(vals);
      return vals;
    } catch (e) {
      console.error(e);
      return {};
    }
  }

  async function fetchMenuTree(context?: Record<string, number>) {
    try {
      const tree = await invoke<BackendMenu[]>("get_menu_tree", {
        filterContext: context || constantValues,
      });
      setBackendMenus(tree);
      
      // Also fetch searchable index for deep search
      try {
        const index = await invoke<Record<string, string[]>>("get_searchable_index");
        setSearchIndex(index);
      } catch (e) {
        console.error("Failed to fetch search index:", e);
      }
    } catch (e) {
      console.error(e);
    }
  }

  // Note: Curves are accessed via their parent dialogs in the menu tree, not via a catchall folder.
  // The get_curves backend command still exists for search functionality.

  // Sync ECU data with resilient error handling
  // Returns SyncResult and updates syncStatus state
  async function doSync(): Promise<SyncResult | null> {
    setSyncing(true);
    setSyncProgress({ current: 0, total: 0, percent: 0 });
    
    // Listen for sync progress events
    const unlisten = await listen<{ current_page: number; total_pages: number; bytes_read: number; total_bytes: number; complete: boolean; failed_page: boolean }>(
      "sync:progress",
      (event) => {
        const { bytes_read, total_bytes, complete } = event.payload;
        const percent = total_bytes > 0 ? Math.round((bytes_read / total_bytes) * 100) : 0;
        setSyncProgress({ current: bytes_read, total: total_bytes, percent });
        if (complete) {
          setSyncing(false);
          setSyncProgress(null);
        }
      }
    );
    
    try {
      const result = await invoke<SyncResult>("sync_ecu_data");
      
      // Store sync status for status bar indicator
      setSyncStatus({
        pages_synced: result.pages_synced,
        pages_failed: result.pages_failed,
        total_pages: result.total_pages,
        errors: result.errors,
      });
      
      // If partial sync, log errors but don't show scary error dialog
      if (result.pages_failed > 0) {
        console.warn(`Partial sync: ${result.pages_synced}/${result.total_pages} pages succeeded`);
        result.errors.forEach(err => console.warn("Sync error:", err));
      }
      
      return result;
    } catch (e) {
      console.error("Sync failed completely:", e);
      return null;
    } finally {
      unlisten();
      setSyncing(false);
      setSyncProgress(null);
    }
  }

  async function connect(options?: ConnectOptions) {
    const targetPort = options?.port ?? selectedPort;
    // Explicit overrides (e.g. from the Connect ECU wizard, which already
    // collected these on its own params step) win over the current UI
    // selection — falling back to state avoids a stale-closure read of
    // values set moments earlier in the same synchronous caller.
    const effectiveBaud = options?.baudRate ?? baudRate;
    const effectiveConnectionType = options?.connectionType ?? connectionType;
    const effectiveTcpHost = options?.tcpHost ?? tcpHost;
    const effectiveTcpPort = options?.tcpPort ?? tcpPort;
    setConnecting(true);
    setSyncProgress(null);
    setSyncStatus(null);
    try {
      if (options?.port && options.port !== selectedPort) {
        setSelectedPort(options.port);
      }
      if (options?.baudRate !== undefined && options.baudRate !== baudRate) {
        setBaudRate(options.baudRate);
      }
      if (options?.connectionType && options.connectionType !== connectionType) {
        setConnectionType(options.connectionType);
      }
      if (options?.tcpHost !== undefined && options.tcpHost !== tcpHost) {
        setTcpHost(options.tcpHost);
      }
      if (options?.tcpPort !== undefined && options.tcpPort !== tcpPort) {
        setTcpPort(options.tcpPort);
      }

      // Sanity-check selected port is still available; refresh list if necessary
      let availablePorts = ports;
      if (!availablePorts.includes(targetPort)) {
        availablePorts = await refreshPorts();
      }

      if (!availablePorts.includes(targetPort)) {
        if (options?.strictPort) {
          return;
        }
        if (availablePorts.length > 0) {
          const fallback = availablePorts[0];
          setSelectedPort(fallback);
          showToast(
            `Selected port '${targetPort}' is not available; using '${fallback}' instead.`,
            "warning",
          );
        } else {
          throw new Error('No serial ports available');
        }
      }

      const portToUse = availablePorts.includes(targetPort)
        ? targetPort
        : availablePorts[0];

      // Connect and get mismatch info directly (no async race)
      // Issue #71 follow-up: the backend's choose_runtime_command already
      // implements ECU-aware Auto selection (Speeduino/MS2/MS3/Unknown stay on
      // Burst; rusEFI/FOME/epicEFI use OCH heuristics). Preemptively forcing
      // OCH here based only on INI och_block_size bypassed that safeguard and
      // collapsed Speeduino throughput to ~14 B/s. Pass Auto through untouched.
      const runtimeMode = connectionRuntimePacketMode || defaultRuntimePacketMode;

      const result = await invoke<ConnectResult>("connect_to_ecu", { 
        portName: portToUse, 
        baudRate: effectiveBaud, 
        timeoutMs, 
        runtimePacketMode: runtimeMode,
        connectionType: effectiveConnectionType,
        tcpHost: effectiveTcpHost,
        tcpPort: effectiveTcpPort
      });
      await checkStatus();
      
      // If there's a signature mismatch, behave based on severity
      if (result.mismatch_info) {
        const mi = result.mismatch_info;
        setSignatureMismatchInfo(mi);
        if (mi.match_type === 'mismatch') {
          // Block automatic sync for full mismatches and require explicit user decision
          console.log("Signature mismatch detected:", mi);
          setSignatureMismatchOpen(true);
          return;
        } else {
          // Partial match: advisory only — warn user but continue to sync
          showToast(
            `Connected: ECU signature partially matches the loaded INI (ECU: ${mi.ecu_signature}). Proceeding with sync.`,
            "warning"
          );
          // continue with sync
        }
      }
      
      // If connected and has definition (and no mismatch), sync ECU data
      const newStatus = await invoke<ConnectionStatus>("get_connection_status");
      if (newStatus.state === "Connected" && newStatus.has_definition) {
        await doSync();
        
        // Save the successful connection port to project config and app memory
        if (currentProject) {
          try {
            await invoke("update_project_connection", {
              port: portToUse,
              baudRate: baudRate,
            });
            setCurrentProject({
              ...currentProject,
              connection: {
                ...currentProject.connection,
                port: portToUse,
                baud_rate: baudRate,
              },
            });
            console.log("Saved connection settings to project");
          } catch (saveError) {
            console.error("Failed to save connection settings:", saveError);
          }
        }

        try {
          await invoke("update_setting", {
            key: "last_serial_port",
            value: portToUse,
          });
          setLastSerialPort(portToUse);
        } catch (saveError) {
          console.error("Failed to save last serial port:", saveError);
        }

        if (options?.silent) {
          showToast(`Auto-connected to ECU on ${portToUse}`, "success");
        }
      }
    } catch (e) {
      // IMPORTANT: Always check status after connection attempt, even on error
      // This ensures the UI shows the correct disconnected state
      await checkStatus();
      if (!options?.silent) {
        const msg = String(e);
        if (/access is denied|access denied/i.test(msg)) {
          try {
            await invoke("release_serial_port_blockers");
          } catch {
            // best-effort cleanup
          }
          showToast(
            "COM port is blocked (often leftover BootCommander from a firmware update). " +
              "Unplug the ECU USB cable, wait 5 seconds, plug back in, then connect again.",
            "warning",
          );
        } else {
          showToast("Connection failed: " + e, "error");
        }
      } else {
        console.debug("Auto-connect attempt failed:", e);
      }
    } finally {
      setConnecting(false);
      setSyncing(false);
    }
  }

  async function disconnect() {
    setConnecting(false);
    setSyncing(false);
    try {
      await invoke("stop_realtime_stream").catch(() => {});
      await invoke("disconnect_ecu");
      useRealtimeStore.getState().clearChannels();
      await checkStatus();
    } catch (e) {
      console.error(e);
    }
  }

  async function refreshPorts(): Promise<string[]> {
    try {
      const listed = await fetchSerialPorts();
      const p = listed.names;
      setPorts(p);
      setPortDetails(listed.details);

      if (p.length > 0) {
        const preferred = resolvePreferredPort({
          projectPort: currentProject?.connection.port ?? null,
          lastSerialPort,
          availablePorts: p,
          currentSelected: selectedPort,
        });
        if (preferred) {
          setSelectedPort(preferred);
        }
      }
      return p;
    } catch (e) {
      console.error("Failed to refresh ports:", e);
      return [];
    }
  }

  async function initializeDefaultTabs() {
    let caps = iniCapabilities;
    if (!caps) {
      try {
        caps = await invoke<IniCapabilities>('get_ini_capabilities');
        setIniCapabilities(caps);
      } catch (e) {
        console.warn('get_ini_capabilities failed during tab init:', e);
      }
    }

    const allowDashboard = caps?.has_frontpage || caps?.has_gauges;
    if (allowDashboard) {
      setTabs([{ id: "dashboard", title: "Dashboard", icon: "dashboard", closable: false }]);
      setTabContents({ dashboard: { type: "dashboard" } });
      setActiveTabId("dashboard");
    } else {
      setTabs([]);
      setTabContents({});
      setActiveTabId(null);
    }
  }

  // Project management functions
  async function createProject(name: string, iniId: string): Promise<boolean> {
    try {
      // Close previous project if one is open
      if (currentProject) {
        try {
          await invoke("close_project");
          setCurrentProject(null);
          setBackendMenus([]);
          setTabs([]);
          setTabContents({});
          setActiveTabId(null);
        } catch (closeErr) {
          console.warn("Failed to close previous project:", closeErr);
        }
      }

      const project = await invoke<CurrentProject>("create_project", { 
        name, 
        iniId,
        tunePath: null 
      });
      
      setCurrentProject(project);
      
      // Show loading spinner while we fetch menus and initialize
      showLoading("Loading project...");
      
      try {
        // Refresh menus for the new project
        const values = await fetchConstants();
        await fetchMenuTree(values);

        await initializeDefaultTabs();
        
        // Refresh projects list
        const projects = await invoke<ProjectInfo[]>("list_projects");
        setAvailableProjects(projects);
        
        showToast(`Project "${name}" created successfully`, "success");
      } catch (menuError) {
        console.error("Failed to load menus:", menuError);
        showToast("Project created but menu loading failed. Some features may be unavailable.", "warning");
      } finally {
        hideLoading();
      }
      return true;
    } catch (e) {
      const { message, details } = formatError(e);
      if (details) {
        showError("Failed to Create Project", message, details);
      } else {
        showToast("Failed to create project: " + message, "error");
      }
      return false;
    }
  }

  /**
   * Connect to the ECU the Connect-ECU wizard just detected, using the exact
   * connection params it already collected. Reuses the full connect() flow
   * (signature-mismatch handling, automatic tune sync on a match, saving the
   * connection to the project) instead of just creating the project record —
   * so finishing the wizard leaves the app actually connected, not just with
   * a new project open.
   */
  async function connectWizardEcu(params: {
    port: string;
    baud: number;
    connectionType: 'Serial' | 'Tcp';
    tcpHost: string;
    tcpPort: number;
  }) {
    await connect({
      port: params.port,
      baudRate: params.baud,
      connectionType: params.connectionType,
      tcpHost: params.tcpHost,
      tcpPort: params.tcpPort,
      strictPort: true,
    });
  }

  // Refresh open views whenever the backend loads a tune (any entry point)
  const refreshOpenTabsRef = useRef<() => Promise<void>>(async () => {});
  refreshOpenTabsRef.current = refreshOpenTabs;
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | null = null;
    listen("tune:loaded", () => { refreshOpenTabsRef.current(); })
      .then((un) => { unlisten = un; })
      .catch(() => {});
    return () => { if (unlisten) unlisten(); };
  }, [isTauri]);

  /** Re-fetch open table/curve tabs so they reflect the current tune */
  async function refreshOpenTabs() {
    const updated = { ...tabContents };
    let changed = false;
    for (const [id, content] of Object.entries(tabContents)) {
      try {
        if (content.type === "table") {
          const data = await invoke<BackendTableData>("get_table_data", { tableName: id });
          updated[id] = { type: "table", data: toTunerTableData(data) };
          changed = true;
        } else if (content.type === "curve") {
          const data = await invoke<BackendCurveData>("get_curve_data", { curveName: id });
          updated[id] = { ...content, data: toCurveData(data) };
          changed = true;
        }
      } catch {
        // keep the tab's previous data
      }
    }
    if (changed) setTabContents(updated);
  }

  /** Import an existing tune file (.msq) into the currently open project */
  async function handleImportTuneIntoProject(tunePath: string) {
    if (!currentProject) return;
    try {
      showLoading("Loading tune file...");
      await invoke("load_tune", { path: tunePath });
      // Refresh constants so the UI reflects the loaded tune
      // (open views refresh via the backend's tune:loaded event)
      const values = await fetchConstants();
      await fetchMenuTree(values);
      showToast("Tune file loaded successfully", "success");
    } catch (e) {
      showToast("Failed to load tune: " + e, "error");
    } finally {
      hideLoading();
    }
  }

  async function openProject(path: string) {
    // Close any open dialogs
    setNewProjectDialogOpen(false);
    showLoading("Loading project...");
    
    try {
      const project = await invoke<CurrentProject>("open_project", { path });
      setCurrentProject(project);
      setBaudRate(project.connection.baud_rate || 115200);

      const opened = await fetchSerialPorts();
      const portList = opened.names;
      setPorts(portList);
      setPortDetails(opened.details);
      const preferred = resolvePreferredPort({
        projectPort: project.connection.port,
        lastSerialPort,
        availablePorts: portList,
        currentSelected: project.connection.port ?? undefined,
      });
      if (preferred) {
        setSelectedPort(preferred);
      }
      
      try {
        // Refresh menus for the project
        const values = await fetchConstants();
        await fetchMenuTree(values);

        await initializeDefaultTabs();
      } catch (menuError) {
        console.error("Failed to load menus:", menuError);
        showToast("Project opened but menu loading failed. Some features may be unavailable.", "warning");
      }
    } catch (e) {
      const { message, details } = formatError(e);
      if (details) {
        showError("Failed to Open Project", message, details);
      } else {
        showToast("Failed to open project: " + message, "error");
      }
    } finally {
      hideLoading();
    }
  }

  const closeProject = useCallback(async () => {
    try {
      await invoke("close_project");
      setCurrentProject(null);
      
      // Clear menus and reset to no-project state
      setBackendMenus([]);
      setTabs([]);
      setTabContents({});
      setActiveTabId(null);
    } catch (e) {
      showToast("Failed to close project: " + e, "error");
    }
  }, [showToast]);

  const handleCreateRestorePoint = useCallback(async () => {
    try {
      const result = await invoke<{ filename: string; size: number; timestamp: string }>("create_restore_point");
      showToast(`Restore point created: ${result.filename}`, "success");
    } catch (e) {
      showToast("Failed to create restore point: " + e, "error");
    }
  }, [showToast]);

  async function handleDeleteProject(projectName: string) {
    try {
      await invoke("delete_project", { projectName });
      showToast(`Project "${projectName}" deleted`, "success");
      // Refresh project list
      const projects = await invoke<ProjectInfo[]>("list_projects");
      setAvailableProjects(projects);
    } catch (e) {
      showToast("Failed to delete project: " + e, "error");
    }
  }

  async function handleBaseMapApply(baseMap: BaseMapResult) {
    try {
      if (currentProject) {
        const result = await invoke<{ applied: string[]; errors: string[] }>("apply_base_map", {
          baseMap: baseMap,
        });
        if (result.applied.length > 0) {
          showToast(`Base map applied: ${result.applied.join(", ")}`, "success");
          // Refresh table data so UI shows new values
          await fetchConstants();
        } else {
          showToast("No matching tables found in the loaded INI — base map could not be applied", "warning");
        }
        if (result.errors.length > 0) {
          showToast(`Base map warnings: ${result.errors.join("; ")}`, "warning");
          console.warn("Base map apply errors:", result.errors);
        }
      } else {
        showToast("Please create a project first before generating a base map", "info");
      }
      setBaseMapDialogOpen(false);
    } catch (e) {
      showToast("Failed to apply base map: " + e, "error");
    }
  }

  // Open a table or dialog in a new tab
  const openTarget = useCallback(
    async (name: string, title?: string, highlightTerm?: string) => {
      await openTargetImpl(
        {
          tabs, tabContents, iniCapabilities,
          setTabs, setTabContents, setActiveTabId,
          setPortEditorAssignments, showToast,
        },
        name, title, highlightTerm,
      );
    },
    [tabs, tabContents, iniCapabilities, showToast]
  );

  // Handle standard built-in targets (std_*)
  const handleStdTarget = useCallback(
    (target: string, label: string) => {
      console.log("[handleStdTarget]", target, label);
      
      switch (target) {
        case "std_realtime":
          if (!iniCapabilities?.has_frontpage && !iniCapabilities?.has_gauges) {
            showToast("Realtime dashboard is not available for this ECU definition.", "warning");
            return;
          }
          // Open the realtime dashboard - create tab if it doesn't exist
          setTabs(prev => {
            if (prev.find(t => t.id === "dashboard")) return prev;
            return [{ id: "dashboard", title: "Dashboard", icon: "dashboard", closable: false }, ...prev];
          });
          setTabContents(prev => {
            if (prev.dashboard) return prev;
            return { ...prev, dashboard: { type: "dashboard" } };
          });
          setActiveTabId("dashboard");
          break;
        case "std_port_edit":
          if (!iniCapabilities?.has_port_editors) {
            showToast("Port Editor is not available for this ECU definition.", "warning");
            return;
          }
          // Open port editor with matching name from INI [PortEditor] section
          openTarget(target, label);
          break;
        case "std_separator":
          // Separator - no action needed
          break;
        case "std_ms2geno2":
          // "Calibrate AFR Sensor" — Speeduino O2 calibration space
          setAfrCalibrationOpen(true);
          break;
        case "std_ms2gentherm":
          // "Calibrate Temperature Sensors" — CLT/IAT thermistor curves
          setTempCalibrationOpen(true);
          break;
        default:
          console.log("Unknown std target:", target);
          // Try to open as a dialog as fallback
          openTarget(target, label);
      }
    },
    [iniCapabilities, openTarget, showToast]
  );

  // Open help topic in a viewer
  const openHelpTopic = useCallback(
    async (topicName: string, title: string) => {
      console.log("[openHelpTopic]", topicName, title);
      
      try {
        const topic = await invoke<HelpTopicData>("get_help_topic", { name: topicName });
        console.log("[openHelpTopic] Got help topic:", topic);
        
        // If there's a web URL and no text content, open directly in browser.
        // web_url comes from the INI definition file (external content), so
        // only http(s) URLs may be opened.
        if (topic.web_url && (!topic.text_lines || topic.text_lines.length === 0)) {
          if (isSafeWebUrl(topic.web_url)) {
            window.open(topic.web_url, "_blank", "noopener,noreferrer");
          } else {
            console.warn("[openHelpTopic] Refusing to open non-http(s) web_url from INI:", topic.web_url);
          }
          return;
        }
        
        // Otherwise, show the help viewer modal
        setHelpTopic(topic);
      } catch (err) {
        console.error("[openHelpTopic] Failed to get help topic:", topicName, err);
      }
    },
    []
  );

  // Call a stub backend command - shows "coming soon" toast on expected error
  // Tab handlers
  const handleTabSelect = useCallback((tabId: string) => {
    setActiveTabId(tabId);
  }, []);

  const handleTabClose = useCallback(
    (tabId: string) => {
      // Don't close tabs marked as non-closable (e.g. Dashboard)
      const tab = tabs.find((t) => t.id === tabId);
      if (tab && tab.closable === false) return;

      const newTabs = tabs.filter((t) => t.id !== tabId);
      const newContents = { ...tabContents };
      delete newContents[tabId];

      setTabs(newTabs);
      setTabContents(newContents);

      if (activeTabId === tabId) {
        setActiveTabId(newTabs[newTabs.length - 1]?.id || "dashboard");
      }
    },
    [tabs, tabContents, activeTabId]
  );

  const closeActiveTab = useCallback(() => {
    if (activeTabId) handleTabClose(activeTabId);
  }, [activeTabId, handleTabClose]);

  const handleTabReorder = useCallback((newTabs: Tab[]) => {
    setTabs(newTabs);
  }, []);

  // Persist the active tab + open-tab list so they can be restored on launch.
  // Debounced so rapid tab switches don't hammer the settings file.
  const saveTabsTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    if (saveTabsTimer.current) clearTimeout(saveTabsTimer.current);
    saveTabsTimer.current = setTimeout(() => {
      void invoke('update_setting', { key: 'last_active_tab', value: activeTabId ?? '' }).catch(() => {});
      // Serialize the tab list (id+title+icon+type) for restore. Only
      // include closable content tabs (skip the dashboard, which is always
      // re-created).
      const serializable = tabs
        .filter((t) => t.id !== 'dashboard' && t.closable !== false)
        .map((t) => ({ id: t.id, title: t.title, icon: t.icon, type: tabContents[t.id]?.type }));
      void invoke('update_setting', { key: 'open_tabs', value: JSON.stringify(serializable) }).catch(() => {});
    }, 500);
    return () => { if (saveTabsTimer.current) clearTimeout(saveTabsTimer.current); };
  }, [tabs, activeTabId, tabContents]);

  // Pop-out windows: handleTabPopout + tab:dock + table:updated listeners.
  const { handleTabPopout } = useTabPopout({
    tabs,
    tabContents,
    handleTabClose,
    showToast,
    setTabs,
    setTabContents,
    setActiveTabId,
  });

  const menuItems: TunerMenuItem[] = useMemo(() => buildMenuItems({
    t, currentProject, tuneModified, connectionState: status.state, ecuType, iniCapabilities, backendMenus, theme,
    sidebarVisible, showEcuMenus: showEcuMenusInMenubar, tabs, openTarget, handleStdTarget, openHelpTopic, showToast,
    closeProject, closeActiveTab, handleCreateRestorePoint,
    setConnectEcuWizardOpen, setImportProjectOpen, setSaveDialogOpen, setLoadDialogOpen,
    setOnlineIniDialogOpen,
    setBurnDialogOpen, setFirmwareUpdateDialogOpen, setRestorePointsOpen, setTuneHistoryOpen, setSettingsDialogOpen,
    setMathChannelsDialogOpen, setAfrDelayTestOpen, setTpsCalibrationOpen, setBaseMapDialogOpen, setTableComparisonOpen,
    setTuneFileDiffOpen, setDynoOverlayOpen, setPluginPanelOpen, agentPanelVisible, setAgentPanelVisible, setConnectionDialogOpen,
    setUserManualOpen, setUserManualSection, setAboutDialogOpen, setSidebarVisible,
    setTheme, setTabs, setTabContents, setActiveTabId,
  }), [backendMenus, theme, sidebarVisible, showEcuMenusInMenubar, agentPanelVisible, status.state, ecuType, iniCapabilities, openTarget, handleStdTarget, openHelpTopic, currentProject, tuneModified, showToast, t, tabs, closeProject, closeActiveTab, handleCreateRestorePoint, setTheme]);
  const supportsNativeMacMenu = isTauri && /Mac/.test(navigator.platform);
  const nativeMacMenuActive = useNativeMacMenu(supportsNativeMacMenu, menuItems, showToast);

  useGlobalShortcuts({
    isConnected: status.state === "Connected",
    tuneModified,
    setConnectEcuWizardOpen,
    setLoadDialogOpen,
    setSaveDialogOpen,
    setBurnDialogOpen,
    setSettingsDialogOpen,
    closeActiveTab,
    nativeMenuOwnsKeys: nativeMacMenuActive,
  });

  // Listen for the agent pop-out window's "dock back" signal: re-show the
  // docked side panel. (Mirrors the tab:dock handling in useTabPopout.)
  // `agent:ask` (the table editors' "Ask AI" button) also opens the panel;
  // the panel itself listens for the payload to pre-fill context.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let unlistenAsk: (() => void) | undefined;
    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        unlisten = await listen('agent:dock', () => setAgentPanelVisible(true));
        unlistenAsk = await listen('agent:ask', () => setAgentPanelVisible(true));
      } catch {
        // non-fatal
      }
    })();
    return () => { unlisten?.(); unlistenAsk?.(); };
  }, []);

  // Toolbar items
  const toolbarItems: ToolbarItem[] = useMemo(() => buildToolbarItems({
    t: tCommon, status, tuneModified, iniCapabilities, isLogging, connectionRuntimePacketMode, defaultRuntimePacketMode,
    setLoadDialogOpen, setSaveDialogOpen, setBurnDialogOpen, setConnectionDialogOpen,
    setSettingsDialogOpen, setActiveTabId, setIsLogging,
  }), [tCommon, status, tuneModified, isLogging, iniCapabilities, connectionRuntimePacketMode, defaultRuntimePacketMode]);

  const sidebarItems: SidebarNode[] = useMemo(() => {
    // Build menu-based sidebar items from INI menus
    // Curves are accessed via their parent dialogs (e.g., Fuel > Injection configuration)
    const menuItems: SidebarNode[] = (backendMenus ?? []).map((menu) => ({
      id: menu.name,
      label: menu.title.replace(/^&/, ""),
      type: "folder" as const,
      children: buildSidebarItems(menu.items, menu.name),
    }));
    
    return menuItems;
  }, [backendMenus]);

  const handleSidebarItemSelect = useCallback(
    (item: SidebarNode & { itemType?: string }, highlightTerm?: string) => {
      console.log('[App] handleSidebarItemSelect called', { id: item.id, label: item.label, type: item.type, itemType: (item as any).itemType, highlightTerm });
      if (item.type === "folder") {
        // Folder clicked - expansion handled by Sidebar component
        console.log('[App] Early return - item.type is folder');
        return;
      }
      // Handle based on the original item type
      if (item.itemType === "Std") {
        console.log('[App] Calling handleStdTarget');
        handleStdTarget(item.id, item.label);
      } else if (item.itemType === "Help") {
        console.log('[App] Calling openHelpTopic');
        openHelpTopic(item.id, item.label);
      } else {
        // Table or Dialog - pass highlightTerm for search result highlighting
        console.log('[App] Calling openTarget for Table/Dialog');
        openTarget(item.id, item.label, highlightTerm);
      }
    },
    [openTarget, handleStdTarget, openHelpTopic]
  );

  // Status bar items - dynamically shows channels from INI FrontPage or defaults
  const statusItems: StatusItem[] = useMemo(() => {
    const items: StatusItem[] = [];

    // Show partial sync warning if any pages failed
    if (syncStatus && syncStatus.pages_failed > 0) {
      items.push({
        id: "sync-warning",
        content: (
          <span 
            className="sync-warning-indicator" 
            title={`Some ECU pages could not be read. This may cause display issues or missing data.\n\nErrors:\n${syncStatus.errors.join('\n')}`}
            style={{ 
              color: '#f59e0b', 
              cursor: 'help',
              display: 'flex',
              alignItems: 'center',
              gap: '4px'
            }}
          >
            <AlertTriangle size={14} aria-hidden /> Partial sync ({syncStatus.pages_synced}/{syncStatus.total_pages})
          </span>
        ),
      });
    }

    if (status.state === "Connected" && statusBarChannels.length > 0) {
      // Realtime channel indicators are now rendered by StatusBar internally
      // (each RealtimeChannelCell subscribes to a single channel)
      // Only static items like sync warnings are added here
    }

    items.push({
      id: "logging",
      content: <LoggingIndicator isLogging={isLogging} duration={logDuration} />,
      align: "right",
    });

    return items;
  }, [status.state, statusBarChannels, isLogging, logDuration, syncStatus]);

  const connectionPhase: ConnectionPhase = useMemo(() => {
    if (signatureMismatchOpen && status.state === "Connected") {
      return "signature-mismatch";
    }
    if (connecting) {
      return "connecting";
    }
    if (syncing) {
      return "syncing";
    }
    if (autoConnectPhase) {
      return autoConnectPhase;
    }
    if (status.state === "Connected") {
      return "connected";
    }
    return "disconnected";
  }, [
    signatureMismatchOpen,
    status.state,
    connecting,
    syncing,
    autoConnectPhase,
  ]);

  const connectionPort =
    selectedPort ||
    currentProject?.connection.port ||
    lastSerialPort ||
    undefined;


  return (
    <>
      {unitsPrompt && (
        <div className="units-backdrop" role="dialog" aria-modal="true" aria-label="Temperature units">
          <div className="units-dialog">
            <h2>Which temperature units does this ECU use?</h2>
            <p>
              This definition selects units with <code>#if CELSIUS</code>, but the project
              does not say which to use. Until it does, temperatures are read as
              <strong> Fahrenheit</strong> — so a 15&nbsp;°C morning shows as 59.
            </p>
            <p className="units-why">
              It is not only cosmetic: AutoTune&rsquo;s minimum-coolant filter is compared
              against this same channel, so the wrong unit silently accepts or rejects
              whole sessions.
            </p>
            <div className="units-actions">
              <button type="button" disabled={unitsBusy} onClick={() => chooseTemperatureUnits(true)}>
                Celsius (°C)
              </button>
              <button type="button" disabled={unitsBusy} onClick={() => chooseTemperatureUnits(false)}>
                Fahrenheit (°F)
              </button>
            </div>
            <p className="units-note">
              Saved to the project&rsquo;s <code>project.properties</code>, the same file and
              key other tuning software uses, so you are asked once. The project reloads to apply it.
            </p>
          </div>
        </div>
      )}
      <TunerLayout
        menuItems={menuItems}
        hideMenuBar={nativeMacMenuActive}
        toolbarItems={toolbarItems}
        tabs={tabs}
        activeTabId={activeTabId}
        onTabSelect={handleTabSelect}
        onTabClose={handleTabClose}
        onTabReorder={handleTabReorder}
        onTabPopout={handleTabPopout}
        sidebarItems={sidebarItems}
        sidebarVisible={sidebarVisible}
        onSidebarToggle={() => setSidebarVisible(!sidebarVisible)}
        onSidebarItemSelect={handleSidebarItemSelect}
        searchIndex={searchIndex}
        statusItems={statusItems}
        connected={status.state === "Connected"}
        ecuName={(status.state === "Connected" ? status.signature : (status.ini_name ? status.ini_name : undefined)) as string | undefined}
        connectionPhase={connectionPhase}
        connectionPort={connectionPort}
        onConnectionClick={() => setConnectionDialogOpen(true)}
        projectName={currentProject?.name}
        unitsSystem={unitsSystem}
        agentPanelVisible={agentPanelVisible}
        onAgentPanelCollapse={() => setAgentPanelVisible(false)}
        onAgentPanelPopOut={handleAgentPopOut}
        realtimeChannels={statusBarChannels}
        channelInfoMap={channelInfoMap}
      >
        <ErrorBoundary>
          <TabContentRouter
            currentProject={currentProject}
            availableProjects={availableProjects}
            status={status}
            ecuType={ecuType}
            iniCapabilities={iniCapabilities}
            activeTabId={activeTabId}
            tabs={tabs}
            tabContents={tabContents}
            setTabContents={setTabContents}
            openProject={openProject}
            setConnectEcuWizardOpen={setConnectEcuWizardOpen}
            setNewProjectDialogOpen={setNewProjectDialogOpen}
            setImportProjectOpen={setImportProjectOpen}
            handleDeleteProject={handleDeleteProject}
            setBurnDialogOpen={setBurnDialogOpen}
            handleTabClose={handleTabClose}
            openTarget={openTarget}
            fetchConstants={fetchConstants}
            fetchMenuTree={fetchMenuTree}
            setConstantValues={setConstantValues}
            constantValues={constantValues}
            portEditorAssignments={portEditorAssignments}
            setPortEditorAssignments={setPortEditorAssignments}
            showToast={showToast}
          />
        </ErrorBoundary>
      </TunerLayout>

      <DialogOverlays
        status={status}
        currentProject={currentProject}
        theme={theme}
        setTheme={setTheme}
        showToast={showToast}
        saveDialogOpen={saveDialogOpen}
        setSaveDialogOpen={setSaveDialogOpen}
        autoBurnOnClose={autoBurnOnClose}
        loadDialogOpen={loadDialogOpen}
        setLoadDialogOpen={setLoadDialogOpen}
        burnDialogOpen={burnDialogOpen}
        setBurnDialogOpen={setBurnDialogOpen}
        refreshTuneModified={refreshTuneModified}
        firmwareUpdateDialogOpen={firmwareUpdateDialogOpen}
        setFirmwareUpdateDialogOpen={setFirmwareUpdateDialogOpen}
        iniCapabilities={iniCapabilities}
        newTuneDialogOpen={newTuneDialogOpen}
        setNewTuneDialogOpen={setNewTuneDialogOpen}
        settingsDialogOpen={settingsDialogOpen}
        setSettingsDialogOpen={setSettingsDialogOpen}
        setUnitsSystem={setUnitsSystem}
        setAutoBurnOnClose={setAutoBurnOnClose}
        showEcuMenusInMenubar={showEcuMenusInMenubar}
        setShowEcuMenusInMenubar={setShowEcuMenusInMenubar}
        setStatus={setStatus}
        setStatusBarChannels={setStatusBarChannels}
        setDefaultRuntimePacketMode={setDefaultRuntimePacketMode}
        mathChannelsDialogOpen={mathChannelsDialogOpen}
        afrDelayTestOpen={afrDelayTestOpen}
        setMathChannelsDialogOpen={setMathChannelsDialogOpen}
        setAfrDelayTestOpen={setAfrDelayTestOpen}
        aboutDialogOpen={aboutDialogOpen}
        setAboutDialogOpen={setAboutDialogOpen}
        connectionDialogOpen={connectionDialogOpen}
        setConnectionDialogOpen={setConnectionDialogOpen}
        ports={ports}
        portDetails={portDetails}
        selectedPort={selectedPort}
        baudRate={baudRate}
        timeoutMs={timeoutMs}
        connectionType={connectionType}
        setConnectionType={setConnectionType}
        tcpHost={tcpHost}
        setTcpHost={setTcpHost}
        tcpPort={tcpPort}
        setTcpPort={setTcpPort}
        setSelectedPort={setSelectedPort}
        handleBaudChange={handleBaudChange}
        handleTimeoutChange={handleTimeoutChange}
        connect={connect}
        disconnect={disconnect}
        refreshPorts={refreshPorts}
        connecting={connecting}
        syncing={syncing}
        syncProgress={syncProgress}
        lastSerialPort={lastSerialPort}
        connectionPhase={connectionPhase}
        iniDefaults={iniDefaults}
        applyIniDefaults={applyIniDefaults}
        connectionRuntimePacketMode={connectionRuntimePacketMode}
        setConnectionRuntimePacketMode={setConnectionRuntimePacketMode}
        newProjectDialogOpen={newProjectDialogOpen}
        setNewProjectDialogOpen={setNewProjectDialogOpen}
        onlineIniDialogOpen={onlineIniDialogOpen}
        setOnlineIniDialogOpen={setOnlineIniDialogOpen}
        connectEcuWizardOpen={connectEcuWizardOpen}
        setConnectEcuWizardOpen={setConnectEcuWizardOpen}
        connectWizardEcu={connectWizardEcu}
        repositoryInis={repositoryInis}
        setRepositoryInis={setRepositoryInis}
        createProject={createProject}
        handleImportTuneIntoProject={handleImportTuneIntoProject}
        baseMapDialogOpen={baseMapDialogOpen}
        setBaseMapDialogOpen={setBaseMapDialogOpen}
        handleBaseMapApply={handleBaseMapApply}
        afrCalibrationOpen={afrCalibrationOpen}
        setAfrCalibrationOpen={setAfrCalibrationOpen}
        tempCalibrationOpen={tempCalibrationOpen}
        setTempCalibrationOpen={setTempCalibrationOpen}
        tpsCalibrationOpen={tpsCalibrationOpen}
        setTpsCalibrationOpen={setTpsCalibrationOpen}
        tableComparisonOpen={tableComparisonOpen}
        setTableComparisonOpen={setTableComparisonOpen}
        tuneFileDiffOpen={tuneFileDiffOpen}
        setTuneFileDiffOpen={setTuneFileDiffOpen}
        dynoOverlayOpen={dynoOverlayOpen}
        setDynoOverlayOpen={setDynoOverlayOpen}
        performanceDialogOpen={performanceDialogOpen}
        setPerformanceDialogOpen={setPerformanceDialogOpen}
        signatureMismatchOpen={signatureMismatchOpen}
        signatureMismatchInfo={signatureMismatchInfo}
        setSignatureMismatchOpen={setSignatureMismatchOpen}
        setSignatureMismatchInfo={setSignatureMismatchInfo}
        fetchConstants={fetchConstants}
        fetchMenuTree={fetchMenuTree}
        doSync={doSync}
        helpTopic={helpTopic}
        setHelpTopic={setHelpTopic}
        userManualOpen={userManualOpen}
        setUserManualOpen={setUserManualOpen}
        userManualSection={userManualSection}
        setUserManualSection={setUserManualSection}
        tuneMismatchOpen={tuneMismatchOpen}
        tuneMismatchInfo={tuneMismatchInfo}
        setTuneMismatchOpen={setTuneMismatchOpen}
        setTuneMismatchInfo={setTuneMismatchInfo}
        errorDialogOpen={errorDialogOpen}
        errorInfo={errorInfo}
        hideError={hideError}
        restorePointsOpen={restorePointsOpen}
        setRestorePointsOpen={setRestorePointsOpen}
        tuneHistoryOpen={tuneHistoryOpen}
        setTuneHistoryOpen={setTuneHistoryOpen}
        importProjectOpen={importProjectOpen}
        setImportProjectOpen={setImportProjectOpen}
        setAvailableProjects={setAvailableProjects}
        setCurrentProject={setCurrentProject}
        setTabs={setTabs}
        setTabContents={setTabContents}
        setActiveTabId={setActiveTabId}
        migrationReportOpen={migrationReportOpen}
        setMigrationReportOpen={setMigrationReportOpen}
        onboardingOpen={onboardingOpen}
        setOnboardingOpen={setOnboardingOpen}
        pluginPanelOpen={pluginPanelOpen}
        setPluginPanelOpen={setPluginPanelOpen}
      />
      {isTauri && <LoadAuditDialog />}
    </>
  );
}

// Main app with theme provider
function App() {
  return (
    <ThemeProvider>
      <AppContent />
    </ThemeProvider>
  );
}

export default App;
