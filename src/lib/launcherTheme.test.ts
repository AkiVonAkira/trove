import { afterEach, describe, expect, it, vi } from "vitest";
import { syncLauncherTweaks, useApp } from "./store";

const tweaks = () => useApp.getState().tweaks;

describe("Quick Find theme", () => {
  afterEach(() => vi.unstubAllGlobals());

  it.each([
    ["dark", '{"dark":true}', true],
    ["light", '{"dark":false}', false],
    ["missing", null, false],
  ] as const)("reads %s tweaks on show", (_, saved, dark) => {
    vi.stubGlobal("localStorage", { getItem: () => saved });
    useApp.setState({ tweaks: { dark: !dark, accent: "#345678" } });
    syncLauncherTweaks();
    expect(tweaks()).toEqual({ dark, accent: "#c2693d" });
  });

  it("follows theme and accent changes from another window", () => {
    let saved: string | null = '{"dark":true,"accent":"#345678"}';
    vi.stubGlobal("localStorage", { getItem: (key: string) => key === "trove.tweaks" ? saved : null });
    syncLauncherTweaks({ key: "trove.tweaks" });
    expect(tweaks()).toEqual({ dark: true, accent: "#345678" });

    saved = null;
    syncLauncherTweaks({ key: "trove.name" });
    expect(tweaks().dark).toBe(true);
    syncLauncherTweaks({ key: null });
    expect(tweaks()).toEqual({ dark: false, accent: "#c2693d" });
  });
});
