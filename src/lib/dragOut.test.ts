import type { MouseEvent, PointerEvent } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { dragProps, launcherDragging } from "./dragOut";

const native = vi.hoisted(() => ({ startDrag: vi.fn(), prepareDrag: vi.fn(), restoreLauncherCursor: vi.fn() }));
vi.mock("./tauri", () => ({ api: native, isTauri: true }));
vi.mock("@crabnebula/tauri-plugin-drag", () => native);

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

function press(handlers: ReturnType<typeof dragProps>) {
  const row = { setPointerCapture() {}, hasPointerCapture: () => true };
  const event = {
    currentTarget: row, target: { closest: () => null }, pointerId: 1, pointerType: "mouse",
    button: 0, buttons: 1, isPrimary: true, clientX: 10, clientY: 10,
  } as unknown as PointerEvent<HTMLElement>;
  handlers.onPointerDown(event);
  return { row, move: (dx: number) => handlers.onPointerMove({ ...event, clientX: 10 + dx }) };
}

it("hands the prepared files to the OS once, as copies, and suppresses the click", async () => {
  const handlers = dragProps("dice");
  const drag = { item: ["d6.stl", "d20.obj"], icon: "thumbnail" };
  native.prepareDrag.mockResolvedValue(drag);
  const { row, move } = press(handlers);
  move(3);
  expect(native.prepareDrag).not.toHaveBeenCalled();
  move(6);
  move(20);
  await vi.waitFor(() => expect(native.startDrag).toHaveBeenCalledOnce());
  expect(native.prepareDrag).toHaveBeenCalledWith("dice", undefined);
  expect(native.startDrag).toHaveBeenCalledWith({ ...drag, mode: "copy" });
  expect(native.restoreLauncherCursor).not.toHaveBeenCalled();
  const click = { currentTarget: row, detail: 1, preventDefault: vi.fn(), stopPropagation: vi.fn() };
  handlers.onClickCapture(click as unknown as MouseEvent<HTMLElement>);
  expect(click.stopPropagation).toHaveBeenCalled();
});

function dragFromLauncher() {
  const classes = new Set<string>();
  const classList = {
    add: (name: string) => classes.add(name), remove: (name: string) => classes.delete(name),
    contains: (name: string) => classes.has(name),
  };
  vi.stubGlobal("document", { documentElement: { classList } });
  native.prepareDrag.mockResolvedValue({ item: ["d6.stl"], icon: "thumbnail" });
  const dismiss = vi.fn();
  press(dragProps("dice", "d6.stl", dismiss)).move(7);
  return dismiss;
}

it("keeps Quick Find out of the way until a drop or cancellation", async () => {
  native.startDrag.mockResolvedValueOnce(undefined);
  const dismiss = dragFromLauncher();
  await vi.waitFor(() => expect(native.startDrag).toHaveBeenCalledOnce());
  expect(launcherDragging()).toBe(true);
  expect(dismiss).not.toHaveBeenCalled();
  expect(native.restoreLauncherCursor).not.toHaveBeenCalled();
  native.startDrag.mock.calls[0][1]();
  await vi.waitFor(() => expect(native.restoreLauncherCursor).toHaveBeenCalledOnce());
  expect(dismiss).toHaveBeenCalledOnce();
  expect(launcherDragging()).toBe(false);
});

it("restores Quick Find when the native drag is refused", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  native.startDrag.mockRejectedValueOnce(new Error("Missing file"));
  const dismiss = dragFromLauncher();
  await vi.waitFor(() => expect(native.restoreLauncherCursor).toHaveBeenCalledOnce());
  expect(dismiss).not.toHaveBeenCalled();
  expect(launcherDragging()).toBe(false);
});
