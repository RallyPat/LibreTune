import { getCurrentWindow, Window } from "@tauri-apps/api/window";

/**
 * Close Tab (⌘W / Ctrl+W) from the native macOS menu.
 *
 * The app menu is shared by every window, so its action runs here, in the main
 * window, even when a pop-out has focus. A focused pop-out is closed, exactly as
 * its own close button does; otherwise the main window's active tab is closed.
 * It never closes the main window, so it never quits the app.
 */
export async function closeTabInFocusedWindow(closeActiveTab: () => void): Promise<void> {
  const focused = await Window.getFocusedWindow();
  if (focused && focused.label !== getCurrentWindow().label) {
    await focused.close();
    return;
  }
  closeActiveTab();
}

/** Close Window (⇧⌘W): the focused window, falling back to this one. */
export async function closeFocusedWindow(): Promise<void> {
  const focused = await Window.getFocusedWindow();
  await (focused ?? getCurrentWindow()).close();
}
