import type { MouseEvent, PointerEvent } from "react";
import { describe, expect, it, vi } from "vitest";
import { dragProps, pastDragThreshold } from "./dragOut";

describe("drag threshold", () => {
  it("keeps a click through small pointer movements", () => {
    expect(pastDragThreshold(0, 0)).toBe(false);
    expect(pastDragThreshold(-3, 4)).toBe(false);
    expect(pastDragThreshold(0, 5.99)).toBe(false);
  });

  it("starts a drag at six pixels in any direction", () => {
    expect(pastDragThreshold(6, 0)).toBe(true);
    expect(pastDragThreshold(0, -6)).toBe(true);
    expect(pastDragThreshold(-5, -4)).toBe(true);
  });
});

const native = vi.hoisted(() => ({ startDrag: vi.fn(), prepareDrag: vi.fn() }));
vi.mock("./tauri", () => ({ api: native, isTauri: true }));
vi.mock("@crabnebula/tauri-plugin-drag", () => native);

it("hands the prepared files to the OS once, as copies, and suppresses the click", async () => {
  const handlers = dragProps("dice");
  const row = { setPointerCapture() {}, hasPointerCapture: () => true };
  const event = {
    currentTarget: row, target: { closest: () => null }, pointerId: 1, pointerType: "mouse",
    button: 0, buttons: 1, isPrimary: true, clientX: 10, clientY: 10,
  } as unknown as PointerEvent<HTMLElement>;
  const drag = { item: ["d6.stl", "d20.obj"], icon: "thumbnail" };
  native.prepareDrag.mockResolvedValue(drag);
  handlers.onPointerDown(event);
  handlers.onPointerMove({ ...event, clientX: 13 });
  expect(native.prepareDrag).not.toHaveBeenCalled();
  handlers.onPointerMove({ ...event, clientX: 16 });
  handlers.onPointerMove({ ...event, clientX: 30 });
  await vi.waitFor(() => expect(native.startDrag).toHaveBeenCalledOnce());
  expect(native.prepareDrag).toHaveBeenCalledWith("dice", undefined);
  expect(native.startDrag).toHaveBeenCalledWith({ ...drag, mode: "copy" });
  const click = { currentTarget: row, detail: 1, preventDefault: vi.fn(), stopPropagation: vi.fn() };
  handlers.onClickCapture(click as unknown as MouseEvent<HTMLElement>);
  expect(click.stopPropagation).toHaveBeenCalled();
});
