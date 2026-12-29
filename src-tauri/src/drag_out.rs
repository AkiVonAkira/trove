use crate::{db::Db, index, launch};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::Connection;
use std::io::Cursor;
use tauri::{
    ipc::InvokeBody,
    plugin::{Builder, Plugin, TauriPlugin},
    Manager, Runtime,
};

const PNG: &str = "data:image/png;base64,";

pub(crate) fn meshes(conn: &Connection, model_id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT path FROM files WHERE model_id=?1 AND is_part=1 AND type IN ('stl','obj') ORDER BY id",
    )?;
    let rows = stmt.query_map([model_id], |row| row.get(0))?;
    rows.collect()
}

fn icon(thumb: Option<&str>) -> String {
    let cached = thumb.and_then(|path| {
        let image = image::open(path).ok()?.thumbnail(96, 96);
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(png.into_inner())
    });
    let bytes = cached
        .as_deref()
        .unwrap_or(include_bytes!("../icons/64x64.png"));
    format!("{PNG}{}", STANDARD.encode(bytes))
}

#[derive(serde::Serialize)]
pub struct Drag {
    item: Vec<String>,
    icon: String,
}

#[tauri::command]
pub async fn prepare_drag(
    app: tauri::AppHandle,
    model_id: String,
    path: Option<String>,
) -> Result<Drag, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let db = app.state::<Db>();
        let (item, thumb) = {
            let conn = db.0.lock().map_err(|e| e.to_string())?;
            let thumb: Option<String> = conn
                .query_row("SELECT thumb FROM models WHERE id=?1", [&model_id], |row| {
                    row.get(0)
                })
                .map_err(|e| e.to_string())?;
            let paths = match path {
                Some(file) => vec![file],
                None => meshes(&conn, &model_id).map_err(|e| e.to_string())?,
            };
            (paths, thumb)
        };
        if item.is_empty() {
            return Err("This model has no STL or OBJ parts.".into());
        }
        Ok(Drag {
            item,
            icon: icon(thumb.as_deref()),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn check_drag(db: &Db, payload: &InvokeBody) -> Result<(), String> {
    let InvokeBody::Json(args) = payload else {
        return Err("Expected file paths.".into());
    };
    let paths = args["item"]
        .as_array()
        .filter(|paths| !paths.is_empty())
        .ok_or("Expected file paths.")?;
    if args["options"]["mode"] != "copy" {
        return Err("Only file copies are allowed.".into());
    }
    let png = args["image"]
        .as_str()
        .and_then(|s| s.strip_prefix(PNG))
        .filter(|s| s.len() <= 65536)
        .and_then(|s| STANDARD.decode(s).ok())
        .ok_or("Expected an inline PNG.")?;
    image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|_| "Invalid drag icon.")?;

    // Only model_id has an index. Check a multi-part drag in one pass over files.
    let known = if paths.len() > 1 {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT path FROM files WHERE path IN (SELECT value FROM json_each(?1))")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([args["item"].to_string()], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        Some(
            rows.collect::<rusqlite::Result<std::collections::HashSet<_>>>()
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let indexed = |path: &str| {
        if let Some(paths) = &known {
            return paths
                .contains(path)
                .then_some(())
                .ok_or_else(|| "That file isn't in the index.".into());
        }
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        index::require_indexed_file(&conn, path)
    };
    for path in paths {
        let path = path.as_str().ok_or("Expected a file path.")?;
        launch::check_document(
            path,
            launch::TargetOs::current(),
            &indexed,
            &launch::probe::meta,
        )?;
    }
    Ok(())
}

#[tauri::command]
pub fn restore_launcher_cursor(window: tauri::Window) -> Result<(), String> {
    if window.label() == "launcher" {
        window
            .set_ignore_cursor_events(false)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

// The plugin exposes only its IPC handler. Register this guard in its place so
// even a direct start_drag call must pass the same checks as the UI.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::<R>::new("drag")
        .invoke_handler(|invoke| {
            if invoke.message.command() != "start_drag" {
                return false;
            }
            tauri::async_runtime::spawn_blocking(move || {
                let db = invoke.message.webview_ref().state::<Db>();
                match check_drag(&db, invoke.message.payload()) {
                    Ok(()) => {
                        let window = invoke.message.webview_ref().window();
                        if window.label() == "launcher" {
                            if let Err(e) = window.set_ignore_cursor_events(true) {
                                invoke.resolver.reject(e.to_string());
                                return;
                            }
                        }
                        tauri_plugin_drag::init().extend_api(invoke);
                    }
                    Err(reason) => invoke.resolver.reject(reason),
                }
            });
            true
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{path::Path, sync::Mutex};

    #[test]
    fn drag_checks_every_document() {
        let conn = crate::db::open(Path::new(":memory:")).unwrap();
        conn.execute_batch(
            "
            INSERT INTO libraries (id,name,type,path) VALUES ('lib','Library','local','folder');
            INSERT INTO models (id,library_id,name,folder) VALUES ('m','lib','Model','folder');
        ",
        )
        .unwrap();
        let file = std::env::current_exe().unwrap();
        let dir = file.parent().unwrap();
        let missing = dir.join("absent.stl");
        for path in [file.as_path(), dir, &missing, Path::new("relative.stl")] {
            conn.execute(
                "INSERT INTO files (model_id,name,type,path) VALUES ('m','part','stl',?1)",
                [path.to_str().unwrap()],
            )
            .unwrap();
        }
        let db = Db(Mutex::new(conn));
        let request = json!({"item": [file], "options": {"mode": "copy"}, "image": icon(None)});
        assert!(check_drag(&db, &request.clone().into()).is_ok());
        for (invalid, reason) in [
            (
                json!(std::env::current_dir().unwrap().join("Cargo.toml")),
                "That file isn't in the index.",
            ),
            (json!("relative.stl"), "Couldn't use that file's location."),
            (json!(dir), "Couldn't read that file right now."),
            (json!(missing), "That file is no longer on disk."),
        ] {
            let mut mixed = request.clone();
            mixed["item"] = json!([file, invalid]);
            assert_eq!(check_drag(&db, &mixed.into()), Err(reason.into()));
        }
        for (key, value) in [
            ("item", json!([])),
            ("item", json!({"data": "text", "types": ["text/plain"]})),
            ("options", json!({"mode": "move"})),
            ("image", json!(file)),
            ("image", json!("data:image/png;base64,AAAA")),
        ] {
            let mut refused = request.clone();
            refused[key] = value;
            assert!(check_drag(&db, &refused.into()).is_err());
        }
    }

    #[test]
    fn drag_icon_uses_cache_or_app_icon() {
        let generic = icon(None);
        assert_eq!(icon(Some("absent.jpg")), generic);
        let cached = icon(Some(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/icons/128x128.png"
        )));
        assert_ne!(cached, generic);
        let bytes = STANDARD.decode(cached.strip_prefix(PNG).unwrap()).unwrap();
        assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 96);
    }
}
