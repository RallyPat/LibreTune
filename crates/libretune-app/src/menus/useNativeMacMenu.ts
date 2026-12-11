import { useEffect, useRef, useState } from "react";
import { Menu, type MenuOptions, type PredefinedMenuItemOptions } from "@tauri-apps/api/menu";
import type { MenuItem } from "../components/tuner-ui";
import { closeFocusedWindow } from "./closeShortcuts";

type NativeItem = NonNullable<MenuOptions["items"]>[number];

function menuText(label: string): string {
  return label.split("\t", 1)[0].replace(/&(.)/g, "$1");
}

const editRoles: Record<string, PredefinedMenuItemOptions["item"]> = {
  undo: "Undo",
  redo: "Redo",
  cut: "Cut",
  copy: "Copy",
  paste: "Paste",
};

function convertItem(item: MenuItem, useEditRoles = false): NativeItem {
  const text = menuText(item.label);
  if (item.separator) return { item: "Separator" };
  if (useEditRoles && editRoles[item.id]) return { text, item: editRoles[item.id] };
  const enabled = !item.disabled;
  if (item.items) {
    return { text, enabled, items: item.items.map(child => convertItem(child)) };
  }
  // Let Tauri allocate a fresh ID. Dropping the old menu unregisters its
  // handlers by ID, which would also unregister replacements with reused IDs.
  const action = {
    text, enabled, action: item.onClick,
    ...(item.nativeShortcut ? { accelerator: item.nativeShortcut } : {}),
  };
  return item.checked === undefined ? action : { ...action, checked: item.checked };
}

function findItem(items: MenuItem[], id: string): MenuItem | undefined {
  for (const item of items) {
    if (item.id === id) return item;
    const found = item.items && findItem(item.items, id);
    if (found) return found;
  }
  return undefined;
}

/** `items` with every entry of the given id removed, at any depth. */
function withoutId(items: MenuItem[], id: string): MenuItem[] {
  return items
    .filter(item => item.id !== id)
    .map(item => (item.items ? { ...item, items: withoutId(item.items, id) } : item));
}

function createMacMenu(allItems: MenuItem[]): Promise<Menu> {
  // On macOS, Settings lives in the app menu with ⌘, and nowhere else.
  const settings = findItem(allItems, "settings");
  const items = withoutId(allItems, "settings");
  const settingsItems: NativeItem[] = settings
    ? [{ text: menuText(settings.label), accelerator: "CmdOrCtrl+,", action: settings.onClick }, { item: "Separator" }]
    : [];
  const menus: NativeItem[] = [{
    text: "LibreTune",
    items: [
      ...settingsItems,
      { item: "Services" }, { item: "Separator" }, { item: "Hide" },
      { item: "HideOthers" }, { item: "ShowAll" }, { item: "Separator" }, { item: "Quit" },
    ],
  }];

  if (!items.some(item => item.id === "edit")) {
    menus.push({
      text: "Edit",
      items: [{ item: "Undo" }, { item: "Redo" }, { item: "Separator" },
        { item: "Cut" }, { item: "Copy" }, { item: "Paste" }, { item: "SelectAll" }],
    });
  }

  for (const item of items) {
    if (item.separator) continue;
    if (item.id === "help") {
      menus.push({
        text: "Window",
        // Not the predefined CloseWindow: it takes ⌘W, which must close a tab
        // (File › Close Tab) and never the main window, or the app quits.
        items: [{ item: "Minimize" }, { item: "Maximize" },
          { text: "Close Window", accelerator: "CmdOrCtrl+Shift+W", action: () => void closeFocusedWindow() },
          { item: "Separator" }, { item: "BringAllToFront" }],
      });
    }
    const children = (item.items ?? []).map(child => convertItem(child, item.id === "edit"));
    if (item.id === "view") children.push({ item: "Separator" }, { item: "Fullscreen" });
    if (item.id === "edit") children.push({ item: "Separator" }, { item: "SelectAll" });
    menus.push({ text: menuText(item.label), enabled: !item.disabled, items: children });
  }
  return Menu.new({ items: menus });
}

export function useNativeMacMenu(
  enabled: boolean,
  items: MenuItem[],
  showToast: (message: string, kind: "error") => void,
): boolean {
  const [active, setActive] = useState(false);
  const queue = useRef(Promise.resolve());

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    queue.current = queue.current.then(async () => {
      if (cancelled) return;
      const menu = await createMacMenu(items);
      try {
        if (cancelled) return;
        const previous = await menu.setAsAppMenu();
        setActive(true);
        await previous?.close().catch(console.error);
      } finally {
        await menu.close().catch(console.error);
      }
    }).catch(error => {
      if (!cancelled) showToast(`Could not switch the macOS menu: ${error}`, "error");
    });
    return () => { cancelled = true; };
  }, [enabled, items, showToast]);

  return active;
}
