import { describe, expect, it, vi } from "vitest";
import type { TFunction } from "i18next";
import { buildMenuItems, type BuildMenuItemsDeps } from "./buildMenuItems";

vi.mock("@tauri-apps/api/window", () => ({
  // No window reports focus: Close Tab acts on the main window's active tab.
  Window: { getFocusedWindow: async () => null },
  getCurrentWindow: () => ({ label: "main", close: vi.fn() }),
}));

function build(overrides: Partial<BuildMenuItemsDeps>) {
  const base: Partial<BuildMenuItemsDeps> = {
    t: ((key: string) => key) as unknown as TFunction,
    currentProject: null,
    tuneModified: false,
    connectionState: "Disconnected",
    ecuType: undefined,
    iniCapabilities: null,
    backendMenus: [],
    sidebarVisible: true,
    showEcuMenus: true,
    tabs: [],
    agentPanelVisible: false,
    ...overrides,
  };
  // Every other dependency is a setter or callback the File menu doesn't call here.
  const deps = new Proxy(base, { get: (target, key: string) => (key in target ? target[key as keyof BuildMenuItemsDeps] : vi.fn()) });
  return buildMenuItems(deps as BuildMenuItemsDeps);
}

const fileItems = (menus: ReturnType<typeof buildMenuItems>) => menus.find(m => m.id === "file")?.items ?? [];

describe("File › Close Tab", () => {
  it("is in the File menu with ⌘W for the native menu, and closes the active tab", async () => {
    const closeActiveTab = vi.fn();
    const item = fileItems(build({ currentProject: { name: "MX5" } as BuildMenuItemsDeps["currentProject"], closeActiveTab }))
      .find(i => i.id === "close-tab");
    expect(item).toMatchObject({ label: "file.closeTab", nativeShortcut: "CmdOrCtrl+W" });
    item?.onClick?.();
    await vi.waitFor(() => expect(closeActiveTab).toHaveBeenCalledOnce());
  });

  it("isn't offered without a project, when there are no tabs to close", () => {
    expect(fileItems(build({})).some(i => i.id === "close-tab")).toBe(false);
  });
});
