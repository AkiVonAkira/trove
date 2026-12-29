import { useState } from "react";
import { Icon } from "../components/Icons";
import { removePrinter, savePrinter, testPrinter, usePrinters, type Printer } from "./store";

function Editor({ printer, close }: { printer?: Printer; close: () => void }) {
  const [name, setName] = useState(printer?.name ?? "");
  const [url, setUrl] = useState(printer?.url ?? "");
  const [secret, setSecret] = useState("");
  const [clear, setClear] = useState(false);
  const [pending, setPending] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [message, setMessage] = useState("");
  const hasKey = printer && printer.key !== "none";
  async function run(action: "save" | "test" | "remove") {
    const draft = { id: printer?.id, name: name.trim(), url: url.trim(), key: clear ? "" : secret || undefined };
    setPending(true);
    setMessage("");
    try {
      if (action === "test") return setMessage(await testPrinter(draft));
      if (action === "remove" && printer) await removePrinter(printer.id);
      else await savePrinter(draft);
      close();
    } catch (error) {
      setMessage(String(error));
    } finally { setPending(false); }
  }
  if (confirm) return <div className="printer-editor">
    Remove {printer?.name} and its local job history? The printer keeps its files and history.
    <div className="printer-actions">
      <button className="btn btn-sm" disabled={pending} onClick={() => setConfirm(false)}>Cancel</button>
      <button className="btn btn-sm btn-primary" disabled={pending} onClick={() => run("remove")}>Remove printer</button>
    </div>
    <div role="status">{message}</div>
  </div>;
  return <form className="printer-editor" onChange={() => setMessage("")}
    onSubmit={(event) => { event.preventDefault(); void run("save"); }}>
    <label>Name<input className="input" required autoFocus disabled={pending} value={name} onChange={(e) => setName(e.target.value)} /></label>
    <label>Moonraker base URL<input className="input" type="url" required disabled={pending} value={url}
      placeholder="http://…" onChange={(e) => setUrl(e.target.value)} /></label>
    <label>API key (optional)<input className="input" type="password" autoComplete="new-password" value={secret}
      placeholder={hasKey && printer.key !== "missing" ? "Leave blank to keep current key" : ""}
      disabled={pending || clear} onChange={(e) => setSecret(e.target.value)} /></label>
    {hasKey && <label><input type="checkbox" checked={clear} disabled={pending}
      onChange={(e) => { setClear(e.target.checked); setSecret(""); }} /> Clear API key</label>}
    <div role="status" className="prog-status">{message}</div>
    <div className="printer-actions">
      <button type="button" className="btn btn-sm" disabled={!url.trim() || pending} onClick={() => run("test")}>Test</button>
      {printer && <button type="button" className="btn btn-sm btn-ghost" disabled={pending} onClick={() => setConfirm(true)}>Remove</button>}
      <span className="spacer" />
      <button type="button" className="btn btn-sm" disabled={pending} onClick={close}>Cancel</button>
      <button className="btn btn-sm btn-primary" disabled={!name.trim() || !url.trim() || pending}>Save</button>
    </div>
  </form>;
}

export function PrintersPanel() {
  const printers = usePrinters((s) => s.printers);
  const [editing, setEditing] = useState<string | null>(null);
  const close = () => setEditing(null);
  return <div className="panel prog-panel printer-panel">
    <div className="panel-h"><Icon name="printer" size={18} /> Printers
      <span className="spacer" />
      {editing === null && <button className="btn btn-sm" onClick={() => setEditing("")}>Add printer</button>}
    </div>
    <p className="muted">Read status and job history from Moonraker.</p>
    {editing === "" && <Editor close={close} />}
    {printers.map((p) => editing === p.id ? <Editor key={p.id} printer={p} close={close} /> :
      <div key={p.id} className="set-row">
        <div><div className="rt">{p.name}</div><div className="rd">{p.url}</div>
          {p.key === "session" && <div role="status" className="rd">Credential store unavailable. API key kept for this session only.</div>}
          {p.key === "missing" && <div className="rd">Enter your API key again for this session.</div>}
        </div>
        <button className="btn btn-sm" disabled={editing !== null} onClick={() => setEditing(p.id)}>Edit</button>
      </div>)}
  </div>;
}
