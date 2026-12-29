import { useState } from "react";
import { Icon } from "../components/Icons";
import { useDataset } from "../data/dataset";
import { useApp } from "../lib/store";
import { isTauri } from "../lib/tauri";
import { Thumb } from "../three/Viewer";
import { linkPrint, refreshPrinter, usePrinterEvents, usePrinters, type Job, type Printer } from "./store";
import "./printers.css";

function label(value: string) {
  return value ? value[0].toUpperCase() + value.slice(1).replace(/_/g, " ") : "Connecting…";
}

function duration(seconds: number) {
  const minutes = Math.round(seconds / 60);
  if (seconds < 60) return Math.round(seconds) + "s";
  return minutes < 60 ? minutes + "m" : Math.floor(minutes / 60) + "h " + (minutes % 60) + "m";
}

function running(p: Printer) {
  return p.state === "printing" || p.state === "paused";
}

function status(p: Printer) {
  return label(p.state) + (running(p) ? " " + Math.round(p.progress * 100) + "%" : "");
}

export function PrinterLines() {
  usePrinterEvents();
  const printers = usePrinters((s) => s.printers);
  const route = useApp((s) => s.route);
  const nav = useApp((s) => s.nav);
  if (!printers.length) return null;
  return <div className="printer-lines">
    {printers.map((p) => <button key={p.id} onClick={() => nav({ name: "printer", id: p.id })}
      className={"nav-item" + (route.name === "printer" && route.id === p.id ? " is-active" : "")}>
      <Icon name="printer" size={18} />
      <span><strong>{p.name}</strong><small title={p.filename}>{status(p)}{running(p) && " · " + p.filename}</small></span>
    </button>)}
  </div>;
}

function Summary({ job }: { job: Job }) {
  const date = new Date(job.start * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
  const filament = job.grams == null ? (job.mm / 1000).toFixed(2) + " m" : job.grams.toFixed(1) + " g";
  return <div className="rd">{date} · {label(job.status)} · {duration(job.seconds)} · {filament}</div>;
}

function JobRow({ job }: { job: Job }) {
  const { MODELS, CREATORS } = useDataset();
  const nav = useApp((s) => s.nav);
  const model = job.model && MODELS.find((m) => m.id === job.model);
  const [query, setQuery] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function link(id: string | null) {
    setBusy(true);
    try {
      await linkPrint(job, id);
      setQuery(null);
    } catch (error) { useApp.getState().toast(String(error)); }
    finally { setBusy(false); }
  }
  const matches = query === null ? [] : MODELS.filter((m) => m.name.toLowerCase().includes(query.trim().toLowerCase())).slice(0, 20);
  return <div className="set-row printer-job">
    <div><div className="rt">{job.filename}</div><Summary job={job} /></div>
    {model ? <div className="printer-actions">
      <button className="btn btn-sm btn-ghost" onClick={() => nav({ name: "model", id: model.id })}>{model.name}</button>
      <button className="btn btn-sm" disabled={busy} onClick={() => link(null)}>Unlink</button>
    </div> : query === null ?
      <button className="btn btn-sm" onClick={() => setQuery("")}>Link model</button> :
      <div className="printer-picker">
        <div className="printer-actions">
          <input className="input" type="search" autoFocus aria-label="Find a model" placeholder="Find a model"
            value={query} onChange={(e) => setQuery(e.target.value)} />
          <button className="btn btn-sm" onClick={() => setQuery(null)}>Cancel</button>
        </div>
        {!matches.length && <div className="rd">No matching models</div>}
        {matches.map((m) => <button className="nav-item" key={m.id} disabled={busy} onClick={() => link(m.id)}>
          {m.name} <small className="muted">{CREATORS.find((c) => c.id === m.creator)?.name}</small>
        </button>)}
      </div>}
  </div>;
}

export function PrinterScreen({ id }: { id: string }) {
  const p = usePrinters((s) => s.printers.find((p) => p.id === id));
  const jobs = usePrinters((s) => s.jobs).filter((j) => j.printer === id);
  const [limit, setLimit] = useState(25);
  if (!p) return null;
  const remaining = p.progress > 0 ? duration(p.elapsed * (1 - p.progress) / p.progress) + " remaining" : "Estimating time";
  return <div className="content-inner fade-in printer-screen">
    <div className="page-head"><h1 className="page-title">{p.name}</h1></div>
    <div className="panel printer-current">
      {running(p) && (p.thumbnail || !isTauri) && <Thumb thumb={p.thumbnail ?? undefined} real={isTauri}
        geometry="vase" color="#d98a4a" className="printer-preview" />}
      <div>
        <div className="panel-h"><Icon name="printer" size={18} /> {status(p)}</div>
        {running(p) && <>
          <strong>{p.filename}</strong>
          <progress aria-label="Print progress" value={p.progress} max={1} />
          <span className="muted">{duration(p.elapsed)} elapsed · {remaining}</span>
        </>}
        {p.message && <p className="muted">{p.message}</p>}
      </div>
    </div>
    <div className="panel">
      <div className="panel-h">Recent jobs <span className="spacer" />
        <button className="btn btn-sm" disabled={p.refreshing} onClick={() => refreshPrinter(id)}>
          <Icon name="refresh" size={15} />{p.refreshing ? "Refreshing…" : "Refresh"}
        </button>
      </div>
      {p.history_error && <div className="prog-status" role="status">{p.history_error}</div>}
      {!jobs.length && !p.refreshing && !p.history_error && <p className="muted">No jobs yet.</p>}
      {jobs.slice(0, limit).map((job) => <JobRow key={job.id} job={job} />)}
      {jobs.length > limit && <button className="btn btn-sm" onClick={() => setLimit(limit + 25)}>Show more</button>}
    </div>
  </div>;
}

export function Prints({ model }: { model: string }) {
  const printers = usePrinters((s) => s.printers);
  const jobs = usePrinters((s) => s.jobs).filter((j) => j.model === model);
  const nav = useApp((s) => s.nav);
  if (!printers.length) return null;
  return <div className="panel printer-prints">
    <div className="panel-h"><Icon name="printer" size={18} /> Prints
      <span className="plate-count">{jobs.filter((j) => j.status === "completed").length} completed</span>
    </div>
    {!jobs.length && <p className="muted">No linked jobs yet.</p>}
    <div className="printer-history">
      {jobs.map((j) => <div className="set-row" key={j.printer + "/" + j.id}>
        <button className="printer-link" onClick={() => nav({ name: "printer", id: j.printer })}>
          <div className="rt">{printers.find((p) => p.id === j.printer)?.name} · {j.filename}</div>
          <Summary job={j} />
        </button>
      </div>)}
    </div>
  </div>;
}
