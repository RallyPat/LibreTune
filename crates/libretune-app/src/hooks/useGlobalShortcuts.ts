import { useEffect } from "react";

export interface UseGlobalShortcutsDeps {
  isConnected: boolean;
  tuneModified: boolean;
  setConnectEcuWizardOpen: (open: boolean) => void;
  setLoadDialogOpen: (open: boolean) => void;
  setSaveDialogOpen: (open: boolean) => void;
  setBurnDialogOpen: (open: boolean) => void;
  setSettingsDialogOpen: (open: boolean) => void;
  /** Close the active tab. Never closes the window or quits. */
  closeActiveTab: () => void;
  /**
   * True while the native macOS menu is installed. Its File › Close Tab (⌘W)
   * and LibreTune › Settings… (⌘,) items own those keys there, so handling
   * them here as well could act twice.
   */
  nativeMenuOwnsKeys?: boolean;
}

/**
 * Global keyboard shortcuts:
 *   Ctrl/Cmd + N → Connect ECU / New Project
 *   Ctrl/Cmd + O → Load Tune
 *   Ctrl/Cmd + S → Save Tune
 *   Ctrl/Cmd + B → Burn Tune (requires connection)
 *   Ctrl/Cmd + W → Close the active tab
 *   Ctrl/Cmd + , → Settings
 *
 * ⌘W and ⌘, are left to the native macOS menu while it is installed.
 */
export function useGlobalShortcuts(deps: UseGlobalShortcutsDeps) {
  const {
    isConnected,
    tuneModified,
    setConnectEcuWizardOpen,
    setLoadDialogOpen,
    setSaveDialogOpen,
    setBurnDialogOpen,
    setSettingsDialogOpen,
    closeActiveTab,
    nativeMenuOwnsKeys = false,
  } = deps;

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const isCtrl = e.ctrlKey || e.metaKey;
      if (isCtrl && !e.shiftKey) {
        switch (e.key.toLowerCase()) {
          case 'n':
            e.preventDefault();
            setConnectEcuWizardOpen(true);
            break;
          case 'o':
            e.preventDefault();
            setLoadDialogOpen(true);
            break;
          case 's':
            e.preventDefault();
            setSaveDialogOpen(true);
            break;
          case 'b':
            e.preventDefault();
            if (isConnected && tuneModified) {
              setBurnDialogOpen(true);
            }
            break;
          case 'w':
            if (nativeMenuOwnsKeys) break;
            e.preventDefault();
            closeActiveTab();
            break;
          case ',':
            if (nativeMenuOwnsKeys) break;
            e.preventDefault();
            setSettingsDialogOpen(true);
            break;
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isConnected, tuneModified, setConnectEcuWizardOpen, setLoadDialogOpen, setSaveDialogOpen, setBurnDialogOpen,
    setSettingsDialogOpen, closeActiveTab, nativeMenuOwnsKeys]);
}
