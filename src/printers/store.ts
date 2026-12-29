import { create } from "zustand";
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useApp } from "../lib/store";
import { isTauri } from "../lib/tauri";
import { fixtures } from "./fixtures";

export interface Printer {
  id: string;
  name: string;
  url: string;
  key: "none" | "stored" | "session" | "missing";
  state: "" | "idle" | "printing" | "paused" | "error" | "offline";
  filename: string;
  elapsed: number;
  progress: number;
  thumbnail: string | null;
  message: string;
  refreshing: boolean;
  history_error: string | null;
}

export interface Job {
  printer: string;
  id: string;
  filename: string;
  start: number;
  status: string;
  seconds: number;
  grams: number | null;
  mm: number;
  model: string | null;
}

export interface Draft {
  id?: string;
  name: string;
  url: string;
  key?: string;
}

interface State {
  printers: Printer[];
  jobs: Job[];
}

const mock = isTauri ? null : fixtures();
export const usePrinters = create<State>(() => mock ?? { printers: [], jobs: [] });

function report(error: unknown) {
  useApp.getState().toast(String(error));
}

let liveVersion = 0;
let jobVersion = 0;
async function loadPrinters() {
  const version = ++liveVersion;
  const printers = await invoke<Printer[]>("printers");
  if (version === liveVersion) usePrinters.setState({ printers });
}

async function loadJobs() {
  const version = ++jobVersion;
  const jobs = await invoke<Job[]>("printer_jobs");
  if (version === jobVersion) usePrinters.setState({ jobs });
}

export function usePrinterEvents() {
  useEffect(() => {
    if (!isTauri) return;
    const subscribe = async (event: string, read: () => Promise<void>) => {
      const stop = await listen(event, () => read().catch(report));
      void read().catch(report);
      return stop;
    };
    const listeners = [subscribe("printers-changed", loadPrinters), subscribe("printer-jobs-changed", loadJobs)];
    return () => { for (const listener of listeners) void listener.then((stop) => stop()).catch(report); };
  }, []);
}

export function testPrinter(draft: Draft): Promise<string> {
  if (isTauri) return invoke("test_printer", { draft });
  return Promise.resolve("Workshop · Moonraker 0.9 · Klipper 0.13");
}

export async function savePrinter(draft: Draft) {
  if (isTauri) {
    await invoke("save_printer", { draft });
    return loadPrinters();
  }
  usePrinters.setState(({ printers }) => {
    const old = printers.find((p) => p.id === draft.id);
    const saved: Printer = {
      state: "idle", elapsed: 0, progress: 0, message: "", filename: "", thumbnail: null,
      history_error: null, refreshing: false, ...old,
      id: draft.id ?? crypto.randomUUID(), name: draft.name, url: draft.url,
      key: draft.key === undefined ? old?.key ?? "none" : draft.key ? "session" : "none",
    };
    return { printers: old ? printers.map((p) => p === old ? saved : p) : [...printers, saved] };
  });
}

export async function removePrinter(id: string) {
  if (isTauri) {
    await invoke("remove_printer", { id });
    await Promise.all([loadPrinters(), loadJobs()]);
  } else {
    usePrinters.setState(({ printers, jobs }) => ({
      printers: printers.filter((p) => p.id !== id), jobs: jobs.filter((j) => j.printer !== id),
    }));
  }
}

export async function refreshPrinter(id: string) {
  if (isTauri) await invoke("refresh_printer", { id }).catch(report);
  else useApp.getState().toast("History refreshed");
}

export async function linkPrint(job: Job, model: string | null) {
  if (isTauri) {
    await invoke("link_print", { printer: job.printer, id: job.id, model });
    return loadJobs();
  }
  usePrinters.setState(({ jobs }) => ({ jobs: jobs.map((j) => j === job ? { ...j, model } : j) }));
  if (model && job.status === "completed") await useApp.getState().setPrintStatus(model, "printed");
}
