import { beforeEach, describe, expect, it, vi } from "vitest";

const { focused, current } = vi.hoisted(() => ({
  focused: { value: null as null | { label: string; close: ReturnType<typeof vi.fn> } },
  current: { label: "main", close: vi.fn() },
}));
vi.mock("@tauri-apps/api/window", () => ({
  Window: { getFocusedWindow: async () => focused.value },
  getCurrentWindow: () => current,
}));

import { closeFocusedWindow, closeTabInFocusedWindow } from "./closeShortcuts";

beforeEach(() => {
  focused.value = null;
  current.close.mockReset();
});

describe("closeTabInFocusedWindow", () => {
  it("closes the active tab when the main window has focus", async () => {
    focused.value = current;
    const closeActiveTab = vi.fn();
    await closeTabInFocusedWindow(closeActiveTab);
    expect(closeActiveTab).toHaveBeenCalledOnce();
    expect(current.close).not.toHaveBeenCalled();
  });

  it("closes a focused pop-out window, not a tab of the main window", async () => {
    const popout = { label: "popout-ve", close: vi.fn() };
    focused.value = popout;
    const closeActiveTab = vi.fn();
    await closeTabInFocusedWindow(closeActiveTab);
    expect(popout.close).toHaveBeenCalledOnce();
    expect(closeActiveTab).not.toHaveBeenCalled();
  });

  it("closes the active tab when no window reports focus", async () => {
    const closeActiveTab = vi.fn();
    await closeTabInFocusedWindow(closeActiveTab);
    expect(closeActiveTab).toHaveBeenCalledOnce();
    expect(current.close).not.toHaveBeenCalled();
  });
});

describe("closeFocusedWindow", () => {
  it("closes the focused window", async () => {
    const popout = { label: "popout-ve", close: vi.fn() };
    focused.value = popout;
    await closeFocusedWindow();
    expect(popout.close).toHaveBeenCalledOnce();
  });

  it("falls back to the current window", async () => {
    await closeFocusedWindow();
    expect(current.close).toHaveBeenCalledOnce();
  });
});
