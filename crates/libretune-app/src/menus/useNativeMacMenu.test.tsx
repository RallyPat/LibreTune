import { act, renderHook, waitFor } from "@testing-library/react";
import type { MenuOptions } from "@tauri-apps/api/menu";
import { expect, it, vi } from "vitest";
import { useNativeMacMenu } from "./useNativeMacMenu";

const { createMenu } = vi.hoisted(() => ({ createMenu: vi.fn() }));
vi.mock("@tauri-apps/api/menu", () => ({ Menu: { new: createMenu } }));
const { closeFocusedWindow } = vi.hoisted(() => ({ closeFocusedWindow: vi.fn(async () => {}) }));
vi.mock("./closeShortcuts", () => ({ closeFocusedWindow }));

it("keeps LibreTune → Settings clickable when the previous native menu is released", async () => {
  // Tauri registers callbacks by ID and removes them when their items are dropped.
  let nextId = 0;
  const callbacks = new Map<string, () => void>();
  let installed: { close: () => Promise<void>; settingsId: string } | null = null;
  createMenu.mockImplementation(async ({ items }: MenuOptions) => {
    const app = items?.find(item => "text" in item && item.text === "LibreTune");
    if (!app || !("items" in app) || typeof app.items === "function") {
      throw new Error("App menu missing");
    }
    const settings = app.items?.[0];
    if (!settings || !("action" in settings) || !settings.action) {
      throw new Error("Settings action missing");
    }

    const settingsId = settings.id ?? String(nextId++);
    const action = settings.action;
    callbacks.set(settingsId, () => action(settingsId));
    const menu = { settingsId, close: async () => { callbacks.delete(settingsId); } };
    return {
      // Closing the creation handle leaves the installed menu alive.
      close: async () => { if (installed !== menu) await menu.close(); },
      setAsAppMenu: async () => {
        const previous = installed;
        installed = menu;
        return previous;
      },
    };
  });

  const firstAction = vi.fn();
  const currentAction = vi.fn();
  const showToast = vi.fn();
  const { rerender } = renderHook(
    ({ action }) => useNativeMacMenu(true, [{
      id: "tools",
      label: "&Tools",
      items: [{ id: "settings", label: "Settings", onClick: action }],
    }], showToast),
    { initialProps: { action: firstAction } },
  );
  await waitFor(() => expect(installed).not.toBeNull());
  const previous = installed;

  rerender({ action: currentAction });
  await waitFor(() => expect(installed).not.toBe(previous));
  await waitFor(() => expect(callbacks.size).toBe(1));
  act(() => { if (installed) callbacks.get(installed.settingsId)?.(); });
  expect(currentAction).toHaveBeenCalledOnce();
  expect(firstAction).not.toHaveBeenCalled();
});

type Native = NonNullable<MenuOptions["items"]>[number];
const submenu = (items: Native[] | undefined, text: string): Native[] => {
  const menu = items?.find(item => "text" in item && item.text === text);
  if (!menu || !("items" in menu) || !Array.isArray(menu.items)) throw new Error(`${text} menu missing`);
  return menu.items as Native[];
};
const texts = (items: Native[]) => items.map(item => ("text" in item ? item.text : "item" in item ? item.item : "?"));

async function installedMenuItems(items: Parameters<typeof useNativeMacMenu>[1]): Promise<Native[]> {
  let captured: Native[] | undefined;
  createMenu.mockImplementation(async ({ items: native }: MenuOptions) => {
    captured = native as Native[];
    return { close: async () => {}, setAsAppMenu: async () => null };
  });
  renderHook(() => useNativeMacMenu(true, items, vi.fn()));
  await waitFor(() => expect(captured).toBeDefined());
  return captured!;
}

it("binds ⌘W to File → Close Tab and moves Close Window to ⇧⌘W", async () => {
  const native = await installedMenuItems([
    { id: "file", label: "&File", items: [{ id: "close-tab", label: "Close &Tab\tCtrl+W", nativeShortcut: "CmdOrCtrl+W", onClick: vi.fn() }] },
    { id: "help", label: "&Help", items: [] },
  ]);
  const closeTab = submenu(native, "File")[0];
  expect(closeTab).toMatchObject({ text: "Close Tab", accelerator: "CmdOrCtrl+W" });

  const windowMenu = submenu(native, "Window");
  // The predefined CloseWindow item owns ⌘W, which closed the main window and quit the app (#425).
  expect(windowMenu.some(item => "item" in item && item.item === "CloseWindow")).toBe(false);
  const closeWindow = windowMenu.find(item => "text" in item && item.text === "Close Window");
  expect(closeWindow).toMatchObject({ accelerator: "CmdOrCtrl+Shift+W" });
  if (closeWindow && "action" in closeWindow && closeWindow.action) closeWindow.action("id");
  expect(closeFocusedWindow).toHaveBeenCalledOnce();
});

it("puts Settings in the app menu with ⌘, and removes it from File and Tools", async () => {
  const open = vi.fn();
  const native = await installedMenuItems([
    { id: "file", label: "&File", items: [{ id: "settings", label: "&Settings…\tCtrl+,", onClick: open }, { id: "exit", label: "E&xit" }] },
    { id: "tools", label: "&Tools", items: [{ id: "math", label: "Math Channels" }, { id: "settings", label: "&Settings…\tCtrl+,", onClick: open }] },
    // A nested submenu is searched too.
    { id: "view", label: "&View", items: [{ id: "more", label: "More", items: [{ id: "settings", label: "&Settings…", onClick: open }, { id: "zoom", label: "Zoom" }] }] },
  ]);
  const settings = submenu(native, "LibreTune")[0];
  expect(settings).toMatchObject({ text: "Settings…", accelerator: "CmdOrCtrl+," });
  if ("action" in settings && settings.action) settings.action("id");
  expect(open).toHaveBeenCalledOnce();
  expect(texts(submenu(native, "File"))).toEqual(["Exit"]);
  expect(texts(submenu(native, "Tools"))).toEqual(["Math Channels"]);
  expect(texts(submenu(submenu(native, "View"), "More"))).toEqual(["Zoom"]);
});
