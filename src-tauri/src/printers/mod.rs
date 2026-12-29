pub(crate) mod history;
mod moonraker;
mod poll;

use crate::db::Db;
pub use history::schema;
use keyring::Entry;
use moonraker::{base_url, Moonraker, Status};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{mpsc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
const MISSING_KEY: &str = "Enter the API key again for this session.";

#[derive(Clone)]
enum Key {
    None,
    Stored(String),
    Session(String),
    Missing,
}

fn entry(id: &str) -> keyring::Result<Entry> {
    Entry::new("Trove Moonraker", id)
}

impl Key {
    fn save(secret: String) -> Self {
        let id = Uuid::new_v4().to_string();
        if entry(&id)
            .and_then(|item| item.set_password(&secret))
            .is_ok()
        {
            Self::Stored(id)
        } else {
            Self::Session(secret)
        }
    }

    fn reference(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Stored(id) => Some(id),
            Self::Session(_) | Self::Missing => Some(""),
        }
    }

    fn forget(&self) {
        if let Self::Stored(id) = self {
            let _ = entry(id).and_then(|item| item.delete_credential());
        }
    }

    fn read(&self) -> Result<Option<String>> {
        match self {
            Self::None => Ok(None),
            Self::Stored(id) => entry(id)
                .and_then(|item| item.get_password())
                .map(Some)
                .map_err(|_| {
                    "Cannot read the API key. Unlock the credential store or enter the key again."
                        .into()
                }),
            Self::Session(key) => Ok(Some(key.clone())),
            Self::Missing => Err(MISSING_KEY.into()),
        }
    }
}

#[derive(Clone)]
struct Config {
    id: String,
    name: String,
    url: String,
    key: Key,
}

#[derive(Default, Serialize, Clone)]
pub struct Live {
    #[serde(flatten)]
    status: Status,
    thumbnail: Option<String>,
    refreshing: bool,
    history_error: Option<String>,
}

struct Worker {
    generation: Uuid,
    config: Config,
    live: Live,
    refresh: mpsc::SyncSender<()>,
    last_poll: Option<Instant>,
}

impl Worker {
    fn request_refresh(&mut self) -> Result<Option<mpsc::Receiver<()>>> {
        match self.refresh.try_send(()) {
            Ok(()) => Ok(None),
            Err(mpsc::TrySendError::Full(())) => Err("Refresh pending".into()),
            Err(mpsc::TrySendError::Disconnected(())) => match self.config.key {
                Key::Stored(_) => {
                    let (tx, rx) = mpsc::sync_channel(1);
                    self.refresh = tx;
                    Ok(Some(rx))
                }
                Key::Missing => Err(MISSING_KEY.into()),
                _ => Err("Printer worker stopped".into()),
            },
        }
    }
}

#[derive(Default)]
struct Fleet(Mutex<BTreeMap<String, Worker>>);

fn database<T>(
    app: &AppHandle,
    action: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
) -> Result<T> {
    let db = app.state::<Db>();
    let mut conn = db.0.lock().map_err(|_| "Library unavailable")?;
    action(&mut conn).map_err(|e| e.to_string())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "Printer worker stopped")?
}

pub fn start(app: &AppHandle) -> Result<()> {
    app.manage(Fleet::default());
    let configs = database(app, |db| {
        let mut stmt = db.prepare("SELECT id,name,url,credential FROM printers")?;
        let rows = stmt.query_map([], |r| {
            Ok(Config {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                key: match r.get::<_, Option<String>>(3)? {
                    None => Key::None,
                    Some(id) if id.is_empty() => Key::Missing,
                    Some(id) => Key::Stored(id),
                },
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    for config in configs {
        poll::start(app, config);
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Printer {
    id: String,
    name: String,
    url: String,
    key: &'static str,
    #[serde(flatten)]
    live: Live,
}

impl From<&Worker> for Printer {
    fn from(w: &Worker) -> Self {
        Self {
            id: w.config.id.clone(),
            name: w.config.name.clone(),
            url: w.config.url.clone(),
            key: match w.config.key {
                Key::None => "none",
                Key::Stored(_) => "stored",
                Key::Session(_) => "session",
                Key::Missing => "missing",
            },
            live: w.live.clone(),
        }
    }
}

#[tauri::command]
pub async fn printers(app: AppHandle) -> Result<Vec<Printer>> {
    let fleet = app.state::<Fleet>();
    let workers = fleet.0.lock().map_err(|_| "Printers unavailable")?;
    let mut list: Vec<_> = workers.values().map(Printer::from).collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

#[derive(Deserialize)]
pub struct Draft {
    id: Option<String>,
    name: String,
    url: String,
    key: Option<String>,
}

fn existing(app: &AppHandle, id: &str) -> Result<Config> {
    app.state::<Fleet>()
        .0
        .lock()
        .map_err(|_| "Printers unavailable")?
        .get(id)
        .map(|w| w.config.clone())
        .ok_or_else(|| "Printer removed".into())
}

impl Draft {
    fn previous(&self, app: &AppHandle) -> Result<Option<Config>> {
        let old = self.id.as_ref().map(|id| existing(app, id)).transpose()?;
        if let Some(config) = &old {
            if config.url != base_url(&self.url)?.as_str()
                && self.key.is_none()
                && config.key.reference().is_some()
            {
                return Err("Enter or clear the API key for the new URL.".into());
            }
        }
        Ok(old)
    }
}

#[tauri::command]
pub async fn test_printer(app: AppHandle, draft: Draft) -> Result<String> {
    blocking(move || {
        let url = base_url(&draft.url)?;
        let old = draft.previous(&app)?;
        let key = match draft.key {
            Some(value) => Some(value).filter(|s| !s.is_empty()),
            None => old.map_or(Ok(None), |config| config.key.read())?,
        };
        Moonraker::new(url, key.as_deref())?.test()
    })
    .await
}

#[tauri::command]
pub async fn save_printer(app: AppHandle, draft: Draft) -> Result<()> {
    blocking(move || {
        let url = base_url(&draft.url)?.to_string();
        let name = draft.name.trim().to_owned();
        if name.is_empty() { return Err("Enter a printer name.".into()); }
        let old = draft.previous(&app)?;
        let id = draft.id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let previous = old.map_or(Key::None, |c| c.key);
        let key = match draft.key {
            None => previous.clone(),
            Some(value) if value.is_empty() => Key::None,
            Some(value) => Key::save(value),
        };
        let saved = database(&app, |db| db.execute(
            "INSERT INTO printers(id,name,url,credential) VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name,url=excluded.url,credential=excluded.credential",
            params![id,name,url,key.reference()]));
        if let Err(e) = saved {
            if key.reference() != previous.reference() { key.forget(); }
            return Err(e);
        }
        if previous.reference() != key.reference() { previous.forget(); }
        poll::start(&app, Config { id, name, url, key });
        Ok(())
    }).await
}

#[tauri::command]
pub async fn remove_printer(app: AppHandle, id: String) -> Result<()> {
    blocking(move || {
        let config = existing(&app, &id)?;
        database(&app, |db| {
            db.execute("DELETE FROM printers WHERE id=?1", [&id])
        })?;
        app.state::<Fleet>()
            .0
            .lock()
            .map_err(|_| "Printers unavailable")?
            .remove(&id);
        config.key.forget();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn refresh_printer(app: AppHandle, id: String) -> Result<()> {
    let fleet = app.state::<Fleet>();
    let mut workers = fleet.0.lock().map_err(|_| "Printers unavailable")?;
    let worker = workers.get_mut(&id).ok_or("Printer removed")?;
    if let Some(rx) = worker.request_refresh()? {
        poll::spawn(app.clone(), worker.config.clone(), worker.generation, rx);
    }
    Ok(())
}

#[tauri::command]
pub async fn printer_jobs(app: AppHandle) -> Result<Vec<history::Print>> {
    blocking(move || database(&app, |db| history::prints(db))).await
}

#[tauri::command]
pub async fn link_print(
    app: AppHandle,
    printer: String,
    id: String,
    model: Option<String>,
) -> Result<()> {
    blocking(move || {
        if database(&app, |db| {
            history::link(db, &printer, &id, model.as_deref())
        })? {
            let _ = app.emit("dataset-changed", ());
        }
        Ok(())
    })
    .await
}

#[test]
fn session_key_stays_out_of_storage_and_webview() {
    let secret = Uuid::new_v4().to_string();
    let config = Config {
        id: "one".into(),
        name: "Workshop".into(),
        url: String::new(),
        key: Key::Session(secret.clone()),
    };
    assert_eq!(config.key.reference(), Some(""));
    let worker = Worker {
        config,
        live: Live::default(),
        generation: Uuid::new_v4(),
        refresh: mpsc::sync_channel(1).0,
        last_poll: None,
    };
    let value = serde_json::to_value(Printer::from(&worker)).unwrap();
    assert_eq!(value["key"], "session");
    assert!(!value.to_string().contains(&secret));
}

#[test]
fn refresh_recovers_stored_keys_only() {
    let mut worker = Worker {
        config: Config {
            id: "one".into(),
            name: "Workshop".into(),
            url: String::new(),
            key: Key::Missing,
        },
        live: Live::default(),
        generation: Uuid::new_v4(),
        refresh: mpsc::sync_channel(1).0,
        last_poll: None,
    };
    assert_eq!(worker.request_refresh().unwrap_err(), MISSING_KEY);
    worker.config.key = Key::Stored("one".into());
    let restarted = worker.request_refresh().unwrap().unwrap();
    assert!(worker.request_refresh().unwrap().is_none());
    assert_eq!(worker.request_refresh().unwrap_err(), "Refresh pending");
    assert_eq!(restarted.try_recv(), Ok(()));
}
