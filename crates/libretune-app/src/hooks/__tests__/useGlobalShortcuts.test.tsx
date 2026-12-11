import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useGlobalShortcuts } from "../useGlobalShortcuts";

function setup(state: { isConnected?: boolean; tuneModified?: boolean; nativeMenuOwnsKeys?: boolean } = {}) {
  const deps = {
    nativeMenuOwnsKeys: state.nativeMenuOwnsKeys ?? false,
    isConnected: state.isConnected ?? false,
    tuneModified: state.tuneModified ?? false,
    setConnectEcuWizardOpen: vi.fn(),
    setLoadDialogOpen: vi.fn(),
    setSaveDialogOpen: vi.fn(),
    setBurnDialogOpen: vi.fn(),
    setSettingsDialogOpen: vi.fn(),
    closeActiveTab: vi.fn(),
  };
  renderHook(() => useGlobalShortcuts(deps));
  return deps;
}

function press(key: string, init: KeyboardEventInit) {
  const event = new KeyboardEvent("keydown", { key, cancelable: true, ...init });
  window.dispatchEvent(event);
  return event;
}

describe("useGlobalShortcuts", () => {
  it.each([["⌘W", { metaKey: true }], ["Ctrl+W", { ctrlKey: true }]])("%s closes the active tab", (_, mods) => {
    const deps = setup();
    const event = press("w", mods);
    expect(deps.closeActiveTab).toHaveBeenCalledOnce();
    expect(event.defaultPrevented).toBe(true);
  });

  it("leaves ⇧⌘W to the native Close Window item", () => {
    const deps = setup();
    const event = press("W", { metaKey: true, shiftKey: true });
    expect(deps.closeActiveTab).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it.each([["⌘,", { metaKey: true }], ["Ctrl+,", { ctrlKey: true }]])("%s opens Settings", (_, mods) => {
    const deps = setup();
    const event = press(",", mods);
    expect(deps.setSettingsDialogOpen).toHaveBeenCalledWith(true);
    expect(event.defaultPrevented).toBe(true);
  });

  it.each([
    ["n", "setConnectEcuWizardOpen"],
    ["o", "setLoadDialogOpen"],
    ["s", "setSaveDialogOpen"],
  ] as const)("⌘%s opens its dialog", (key, opener) => {
    const deps = setup();
    press(key, { metaKey: true });
    expect(deps[opener]).toHaveBeenCalledWith(true);
  });

  it("⌘B opens Burn only when connected with changes", () => {
    const idle = setup();
    press("b", { metaKey: true });
    expect(idle.setBurnDialogOpen).not.toHaveBeenCalled();
  });

  it("⌘B opens Burn when connected with changes", () => {
    const ready = setup({ isConnected: true, tuneModified: true });
    press("b", { metaKey: true });
    expect(ready.setBurnDialogOpen).toHaveBeenCalledWith(true);
  });

  it("leaves ⌘W and ⌘, to the native macOS menu while it is installed", () => {
    const deps = setup({ nativeMenuOwnsKeys: true });
    const w = press("w", { metaKey: true });
    const comma = press(",", { metaKey: true });
    // The menu items carry these keys; acting here too would close two tabs.
    expect(deps.closeActiveTab).not.toHaveBeenCalled();
    expect(deps.setSettingsDialogOpen).not.toHaveBeenCalled();
    expect(w.defaultPrevented || comma.defaultPrevented).toBe(false);
  });

  it("ignores W without a modifier", () => {
    const deps = setup();
    press("w", {});
    expect(deps.closeActiveTab).not.toHaveBeenCalled();
  });
});
