use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

pub fn schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS printers (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, url TEXT UNIQUE NOT NULL, credential TEXT
        );
        CREATE TABLE IF NOT EXISTS printer_jobs (
            printer TEXT NOT NULL REFERENCES printers(id) ON DELETE CASCADE,
            job_id TEXT NOT NULL, filename TEXT NOT NULL, status TEXT NOT NULL,
            start_time REAL NOT NULL, print_duration REAL NOT NULL, filament_used REAL NOT NULL,
            grams REAL, model TEXT, manual INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(printer, job_id)
        );",
    )
}

#[derive(Deserialize)]
pub struct Metadata {
    pub filament_weight_total: Option<f64>,
}

#[derive(Deserialize)]
pub struct Job {
    pub job_id: String,
    pub filename: String,
    pub status: String,
    pub start_time: f64,
    pub print_duration: f64,
    pub filament_used: f64,
    pub metadata: Option<Metadata>,
}

#[derive(Serialize)]
pub struct Print {
    printer: String,
    id: String,
    filename: String,
    status: String,
    start: f64,
    seconds: f64,
    mm: f64,
    grams: Option<f64>,
    model: Option<String>,
}

pub fn prints(db: &Connection) -> Result<Vec<Print>> {
    let mut stmt = db.prepare(
        "SELECT printer, job_id, filename, status, start_time,
        print_duration, filament_used, grams, model FROM printer_jobs ORDER BY start_time DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Print {
            printer: r.get(0)?,
            id: r.get(1)?,
            filename: r.get(2)?,
            status: r.get(3)?,
            start: r.get(4)?,
            seconds: r.get(5)?,
            mm: r.get(6)?,
            grams: r.get(7)?,
            model: r.get(8)?,
        })
    })?;
    rows.collect()
}

fn normalized(stem: &str) -> String {
    stem.split(['_', '-', ' '])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn stem(file: &str) -> &str {
    let name = file.rsplit(['/', '\\']).next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

#[derive(Default)]
pub(crate) struct Candidates(HashMap<String, Option<String>>);

impl Candidates {
    pub(crate) fn read(db: &Connection) -> Result<Self> {
        let mut stmt = db.prepare(
            "SELECT id, folder, 0 FROM models
            UNION ALL SELECT model_id, name, 1 FROM files WHERE is_part = 1",
        )?;
        let mut rows = stmt.query([])?;
        let mut names = Self::default();
        while let Some(row) = rows.next()? {
            let path: String = row.get(1)?;
            let name = if row.get::<_, bool>(2)? {
                stem(&path)
            } else {
                Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            };
            names.add(name, row.get(0)?);
        }
        Ok(names)
    }

    fn add(&mut self, name: &str, id: String) {
        let key = normalized(name);
        if key.is_empty() {
            return;
        }
        self.0
            .entry(key)
            .and_modify(|candidate| {
                if candidate.as_ref() != Some(&id) {
                    *candidate = None;
                }
            })
            .or_insert(Some(id));
    }

    pub(crate) fn best(&self, file: &str) -> Option<&str> {
        static TAIL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?i)(?:_plate_\d+|_[a-z][a-z0-9+ .-]*_\d+(?:\.\d+)?(?:mm)?_(?:\d+[dhms])+)+$",
            )
            .unwrap()
        });
        let key = normalized(&TAIL.replace(stem(file), ""));
        self.0.get(&key)?.as_deref()
    }
}

fn mark_printed(db: &Connection, model: &str) -> Result<bool> {
    Ok(db.execute(
        "INSERT INTO print_status (model_id,status,updated) VALUES (?1,'printed',datetime('now'))
        ON CONFLICT(model_id) DO UPDATE SET status='printed', updated=excluded.updated
        WHERE status IN ('', 'queued')",
        [model],
    )? != 0)
}

pub fn link(db: &mut Connection, printer: &str, id: &str, model: Option<&str>) -> Result<bool> {
    let tx = db.transaction()?;
    let status: String = tx.query_row(
        "UPDATE printer_jobs SET model=?3, manual=1
        WHERE printer=?1 AND job_id=?2 AND (?3 IS NULL OR EXISTS (SELECT 1 FROM models WHERE id=?3))
        RETURNING status",
        params![printer, id, model],
        |r| r.get(0),
    )?;
    let changed = match model {
        Some(id) if status == "completed" => mark_printed(&tx, id)?,
        _ => false,
    };
    tx.commit()?;
    Ok(changed)
}

pub fn merge(
    db: &mut Connection,
    printer: &str,
    jobs: &[Job],
    candidates: &Candidates,
) -> Result<bool> {
    let tx = db.transaction()?;
    let mut changed = false;
    for job in jobs {
        let old: Option<(String, Option<String>, bool)> = tx
            .query_row(
                "SELECT status,model,manual FROM printer_jobs WHERE printer=?1 AND job_id=?2",
                params![printer, job.job_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let model = match &old {
            Some((_, choice, true)) => choice.as_deref(),
            _ => candidates.best(&job.filename),
        };
        tx.execute("INSERT INTO printer_jobs
            (printer,job_id,filename,status,start_time,print_duration,filament_used,grams,model)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
            ON CONFLICT(printer, job_id) DO UPDATE SET filename=excluded.filename,
            status=excluded.status, start_time=excluded.start_time, print_duration=excluded.print_duration,
            filament_used=excluded.filament_used, grams=excluded.grams, model=excluded.model",
            params![printer,job.job_id,job.filename,job.status,job.start_time,job.print_duration,
                    job.filament_used,job.metadata.as_ref().and_then(|m| m.filament_weight_total),model])?;
        let already_linked = old
            .as_ref()
            .is_some_and(|(status, prev, _)| status == "completed" && prev.as_deref() == model);
        if job.status == "completed" && !already_linked {
            if let Some(id) = model {
                changed |= mark_printed(&tx, id)?;
            }
        }
    }
    tx.commit()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_unique_names() {
        let mut names = Candidates::default();
        for (name, id) in [
            ("Cable Tray", "a"),
            ("Cable_Tray", "a"),
            ("Cable Tray Pro", "b"),
            ("foot", "a"),
            ("foot", "b"),
            ("Gear.2", "c"),
        ] {
            names.add(name, id.into());
        }
        for (file, id) in [
            ("Cable_Tray_PLA_0.2_1h2m.gcode", Some("a")),
            ("cable-tray_PETG-CF_0.16mm_42m_plate_4.gcode", Some("a")),
            ("Folder/CABLE -- Tray_Pro_plate_10.gcode", Some("b")),
            ("Gear.2.gcode", Some("c")),
            ("foot.gcode", None),
            ("Cable.gcode", None),
            ("Cable Tray Max.gcode", None),
            ("random.gcode", None),
        ] {
            assert_eq!(names.best(file), id, "{file}");
        }
    }

    #[test]
    fn overrides_and_status_survive_refresh() {
        let mut db = crate::db::open(Path::new(":memory:")).unwrap();
        schema(&db).unwrap();
        db.execute_batch("INSERT INTO printers(id,name,url) VALUES ('one','Desk','one'), ('two','Bench','two');
            INSERT INTO libraries(id,name,type,path) VALUES ('lib','Test','local','test');
            INSERT INTO models(id,library_id,name,folder) VALUES ('a','lib','A','Vase'),('b','lib','B','Tray');
            INSERT INTO print_status(model_id,status) VALUES ('a','queued');").unwrap();
        let names = Candidates::read(&db).unwrap();
        let mut jobs = vec![Job {
            job_id: "1".into(),
            filename: "Vase.gcode".into(),
            status: "cancelled".into(),
            start_time: 10.,
            print_duration: 3.,
            filament_used: 13.,
            metadata: None,
        }];
        let status = |db: &Connection, id: &str| {
            db.query_row(
                "SELECT status FROM print_status WHERE model_id=?1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
        };
        assert!(!merge(&mut db, "one", &jobs, &names).unwrap());
        assert_eq!(status(&db, "a"), "queued");
        jobs[0].status = "completed".into();
        assert!(merge(&mut db, "one", &jobs, &names).unwrap());
        assert_eq!(status(&db, "a"), "printed");
        db.execute("UPDATE print_status SET status='queued'", [])
            .unwrap();
        assert!(!merge(&mut db, "one", &jobs, &names).unwrap());
        assert_eq!(status(&db, "a"), "queued");
        assert!(link(&mut db, "one", "1", Some("b")).unwrap());
        assert_eq!(status(&db, "b"), "printed");
        merge(&mut db, "one", &jobs, &names).unwrap();
        assert_eq!(prints(&db).unwrap()[0].model.as_deref(), Some("b"));
        link(&mut db, "one", "1", None).unwrap();
        merge(&mut db, "one", &jobs, &names).unwrap();
        assert!(prints(&db).unwrap()[0].model.is_none());
        db.execute("UPDATE print_status SET status='reserved'", [])
            .unwrap();
        assert!(!merge(&mut db, "two", &jobs, &names).unwrap());
        assert_eq!(status(&db, "a"), "reserved");
        assert!(prints(&db)
            .unwrap()
            .iter()
            .any(|p| p.printer == "two" && p.model.as_deref() == Some("a")));
    }
}
