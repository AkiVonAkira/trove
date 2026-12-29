import { expect, it } from "vitest";
import { useApp } from "../lib/store";
import { linkPrint, removePrinter, savePrinter, usePrinters } from "./store";

it("links a completed print, keeps the status on unlink and removes only that printer's jobs", async () => {
  const snapshot = usePrinters.getState;
  const job = snapshot().jobs.find((j) => !j.model)!;
  const status = () => useApp.getState().data.MODELS.find((m) => m.id === "m1")?.printStatus;
  expect(status()).toBe("queued");
  await linkPrint(job, "m1");
  const linked = snapshot().jobs.find((j) => j.id === job.id)!;
  expect(linked.model).toBe("m1");
  expect(status()).toBe("printed");
  await linkPrint(linked, null);
  expect(snapshot().jobs.find((j) => j.id === job.id)?.model).toBeNull();
  expect(status()).toBe("printed");
  await savePrinter({ name: "Bench", url: "fixture", id: "bench" });
  await removePrinter("bench");
  expect(snapshot().jobs.length).toBeGreaterThan(0);
  await removePrinter(job.printer);
  expect(snapshot().jobs).toEqual([]);
});
