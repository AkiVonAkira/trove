import type { MouseEvent, PointerEvent } from "react";
import type { Model, ModelFile } from "../data/types";
import { api, isTauri } from "./tauri";
import "./dragOut.css";

export function launcherDragging() {
  return document.documentElement.classList.contains("lz-dragging");
}

async function start(row: HTMLElement, press: Press, modelId: string, path?: string, dismissLauncher?: () => void) {
  if (!isTauri) {
    console.debug("Drag out: " + (path ?? modelId));
    return;
  }
  const [{ startDrag }, drag] = await Promise.all([
    import("@crabnebula/tauri-plugin-drag"),
    api.prepareDrag(modelId, path),
  ]);
  if (presses.get(row) !== press || !row.hasPointerCapture(press.pointerId)) return;
  const options = { ...drag, mode: "copy" } as const;
  if (!dismissLauncher) return startDrag(options);

  document.documentElement.classList.add("lz-dragging");
  try {
    // On GTK and macOS startDrag resolves before the drop or cancellation.
    await new Promise<void>((finish, reject) => {
      startDrag(options, () => finish()).catch(reject);
    });
    dismissLauncher();
  } finally {
    try {
      await api.restoreLauncherCursor();
    } finally {
      document.documentElement.classList.remove("lz-dragging");
    }
  }
}

type Press = { pointerId: number; x: number; y: number; dragged: boolean };
const presses = new WeakMap<HTMLElement, Press>();

export function dragProps(modelId: string, path?: string, dismissLauncher?: () => void) {
  return {
    onPointerDown(e: PointerEvent<HTMLElement>) {
      const row = e.currentTarget;
      presses.delete(row);
      if (!e.isPrimary || e.button !== 0 || e.pointerType === "touch") return;
      const button = (e.target as Element).closest("button");
      if (button && button !== row) return;
      row.setPointerCapture(e.pointerId);
      presses.set(row, { pointerId: e.pointerId, x: e.clientX, y: e.clientY, dragged: false });
    },
    onPointerMove(e: PointerEvent<HTMLElement>) {
      const press = presses.get(e.currentTarget);
      if (!press || press.dragged || press.pointerId !== e.pointerId || !(e.buttons & 1)) return;
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < 6) return;
      press.dragged = true;
      void start(e.currentTarget, press, modelId, path, dismissLauncher).catch((reason) => console.warn("Could not drag file:", reason));
    },
    onLostPointerCapture(e: PointerEvent<HTMLElement>) {
      if (!presses.get(e.currentTarget)?.dragged) presses.delete(e.currentTarget);
    },
    onClickCapture(e: MouseEvent<HTMLElement>) {
      if (e.detail && presses.get(e.currentTarget)?.dragged) {
        e.preventDefault();
        e.stopPropagation();
      }
      presses.delete(e.currentTarget);
    },
  };
}

export function partDragProps(model: Model, file?: ModelFile) {
  if (!file) return {};
  const path = file.path ?? (!isTauri && `${model.folder}/${file.name}`);
  return path ? dragProps(model.id, path) : {};
}
