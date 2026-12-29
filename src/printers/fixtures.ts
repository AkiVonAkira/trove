import type { Job, Printer } from "./store";

export function fixtures() {
  const all = import.meta.env.DEV && typeof window !== "undefined" && new URLSearchParams(location.search).has("printers");
  const states: Printer["state"][] = all ? ["printing", "paused", "idle", "offline", "error"] : ["printing"];
  const printers = states.map((state, i): Printer => ({
    id: state, name: ["Workshop", "Studio", "Desk", "Bench", "Lab"][i], state,
    url: typeof window === "undefined" ? "" : location.origin + "/" + state,
    key: "none", filename: "Helix_vase.gcode", elapsed: 7860, progress: 0.42, thumbnail: null,
    message: state === "error" ? "Printer shutdown" : "", refreshing: false, history_error: null,
  }));
  const jobs: Job[] = [
    { printer: "printing", id: "3", filename: "Cable_Tray.gcode", status: "completed", start: 1797937200,
      seconds: 10920, grams: 31, mm: 10410, model: "m2" },
    { printer: "printing", id: "2", filename: "Bracket_plate_2.gcode", status: "completed", start: 1797837200,
      seconds: 3270, grams: null, mm: 5100, model: null },
    { printer: "printing", id: "1", filename: "Cable_Tray.gcode", status: "cancelled", start: 1797737200,
      seconds: 870, grams: null, mm: 710, model: "m2" },
  ];
  return { printers, jobs };
}
