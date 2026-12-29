// The fork has its own app identity, so it starts with an empty data folder. On its first
// start it takes a copy of the official app's index and previews. It only reads there.

use rusqlite::{params, Connection};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const OFFICIAL_ID: &str = "io.spoolr.trove";

/// Copies the official app's index into `data` and its previews into `cache` when `data`
/// has no index yet. Tauri names both folders after the app's identifier, so the official
/// ones sit beside ours. A failed copy is logged and the app starts with an empty index.
pub fn copy_official(data: &Path, cache: Option<&Path>) {
    let thumbs = cache.map(|c| (c.with_file_name(OFFICIAL_ID).join("thumbs"), c.join("thumbs")));
    match copy_from(&data.with_file_name(OFFICIAL_ID), thumbs, data) {
        Ok(true) => eprintln!("[first start] copied the official app's library list"),
        Ok(false) => {}
        Err(e) => eprintln!("[first start] could not copy the official app's library list: {e}"),
    }
}

/// `trove.db` appears by a rename once the copy is complete, so a start that is cut short
/// copies again.
fn copy_from(official: &Path, thumbs: Option<(PathBuf, PathBuf)>, data: &Path) -> io::Result<bool> {
    let ours = data.join("trove.db");
    let theirs = official.join("trove.db");
    if ours.try_exists()? || !theirs.try_exists()? {
        return Ok(false);
    }
    let staged = data.join("trove.db.copying");
    copy_index(&theirs, &staged)?;
    if let Some((from, to)) = thumbs {
        // A preview that did not come over is rendered again, so it never stops the copy.
        if let Err(e) = copy_files(&from, &to) {
            eprintln!("[first start] some previews were not copied: {e}");
        }
        point_thumbs_at(&staged, &from, &to).map_err(io::Error::other)?;
    }
    fs::rename(&staged, &ours)?;
    Ok(true)
}

// SQLite writes a -shm file beside a WAL database even for a reader, so the official
// database is never opened. Its files are copied and SQLite opens the copy.
fn copy_index(theirs: &Path, staged: &Path) -> io::Result<()> {
    let their_wal = beside(theirs, "-wal");
    for _ in 0..5 {
        discard(staged)?;
        let before = (stamp(theirs)?, stamp(&their_wal)?);
        fs::copy(theirs, staged)?;
        if before.1.is_some() {
            match fs::copy(&their_wal, beside(staged, "-wal")) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                copied => copied?,
            };
        }
        let unchanged = (stamp(theirs)?, stamp(&their_wal)?) == before;
        if unchanged && fold_wal(staged).unwrap_or(false) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    discard(staged)?;
    Err(io::Error::other("it is damaged, or the official app kept writing to it"))
}

/// Moves the copied log into the copied database, so one file holds everything. Returns
/// whether the result is a sound database.
fn fold_wal(staged: &Path) -> rusqlite::Result<bool> {
    let conn = Connection::open(staged)?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    let answer: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    Ok(answer == "ok")
}

/// The index holds each preview's full path, which still names the official folder.
fn point_thumbs_at(staged: &Path, from: &Path, to: &Path) -> rusqlite::Result<()> {
    let folder = |p: &Path| format!("{}{}", p.to_string_lossy(), std::path::MAIN_SEPARATOR);
    Connection::open(staged)?.execute(
        "UPDATE models SET thumb = ?2 || substr(thumb, length(?1) + 1)
         WHERE substr(thumb, 1, length(?1)) = ?1",
        params![folder(from), folder(to)],
    )?;
    Ok(())
}

fn copy_files(from: &Path, to: &Path) -> io::Result<()> {
    if !from.try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    let mut failed = None;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            if let Err(e) = fs::copy(entry.path(), to.join(entry.file_name())) {
                failed = Some(e);
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn stamp(path: &Path) -> io::Result<Option<(u64, SystemTime)>> {
    match fs::metadata(path) {
        Ok(m) => Ok(Some((m.len(), m.modified()?))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn discard(staged: &Path) -> io::Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        match fs::remove_file(beside(staged, suffix)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Folders {
        root: PathBuf,
        data: PathBuf,
        cache: PathBuf,
        official: PathBuf,
        official_thumbs: PathBuf,
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn folders(test: &str) -> Folders {
        let root = std::env::temp_dir().join(format!("trove_first_start_{test}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let f = Folders {
            data: root.join("data").join("com.kayzel.trove"),
            cache: root.join("cache").join("com.kayzel.trove"),
            official: root.join("data").join(OFFICIAL_ID),
            official_thumbs: root.join("cache").join(OFFICIAL_ID).join("thumbs"),
            root,
        };
        for dir in [&f.data, &f.official, &f.official_thumbs] {
            fs::create_dir_all(dir).unwrap();
        }
        f
    }

    fn add_model(conn: &Connection, id: &str, thumb: &Path) {
        conn.execute_batch("INSERT OR IGNORE INTO libraries(id,name,type,path) VALUES ('lib','Prints','local','/prints')").unwrap();
        conn.execute(
            "INSERT INTO models(id,library_id,name,folder,thumb) VALUES (?1,'lib',?1,'/prints',?2)",
            params![id, thumb.to_string_lossy()],
        )
        .unwrap();
    }

    fn thumbs(f: &Folders) -> Vec<(String, String)> {
        let conn = crate::db::open(&f.data.join("trove.db")).unwrap();
        let mut st = conn.prepare("SELECT id, thumb FROM models ORDER BY id").unwrap();
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.clone(), (fs::read(&p).unwrap(), fs::metadata(&p).unwrap().modified().unwrap())))
            .collect()
    }

    #[test]
    fn first_start_copies_an_open_official_index_and_leaves_its_folders_untouched() {
        let f = folders("copies");
        let preview = f.official_thumbs.join("one.jpg");
        fs::write(&preview, "picture").unwrap();
        // The official app is still open, so these rows are only in its log.
        let running = crate::db::open(&f.official.join("trove.db")).unwrap();
        add_model(&running, "one", &preview);
        add_model(&running, "two", Path::new("/elsewhere/two.jpg"));
        assert!(fs::metadata(f.official.join("trove.db-wal")).unwrap().len() > 0);
        let before = (snapshot(&f.official), snapshot(&f.official_thumbs));

        copy_official(&f.data, Some(&f.cache));

        assert_eq!((snapshot(&f.official), snapshot(&f.official_thumbs)), before);
        let ours = f.cache.join("thumbs").join("one.jpg");
        assert_eq!(fs::read_to_string(&ours).unwrap(), "picture");
        assert_eq!(
            thumbs(&f),
            [("one".into(), ours.to_string_lossy().into_owned()), ("two".into(), "/elsewhere/two.jpg".into())]
        );
        assert!(!f.data.join("trove.db.copying").exists());
    }

    #[test]
    fn a_later_start_never_overwrites_our_index() {
        let f = folders("once");
        let official = crate::db::open(&f.official.join("trove.db")).unwrap();
        add_model(&official, "first", Path::new(""));
        copy_official(&f.data, Some(&f.cache));
        add_model(&official, "later", Path::new(""));
        add_model(&crate::db::open(&f.data.join("trove.db")).unwrap(), "ours", Path::new(""));

        copy_official(&f.data, Some(&f.cache));

        let ids: Vec<_> = thumbs(&f).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["first", "ours"]);
    }

    #[test]
    fn a_copy_that_was_cut_short_is_made_again() {
        let f = folders("cut_short");
        add_model(&crate::db::open(&f.official.join("trove.db")).unwrap(), "one", Path::new(""));
        fs::write(f.data.join("trove.db.copying"), "half a copy").unwrap();
        fs::write(f.data.join("trove.db.copying-wal"), "half a log").unwrap();

        copy_official(&f.data, Some(&f.cache));

        assert_eq!(thumbs(&f).len(), 1);
    }

    #[test]
    fn a_missing_or_damaged_official_index_leaves_our_folder_empty() {
        let f = folders("nothing");
        copy_official(&f.data, Some(&f.cache));
        assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);

        fs::write(f.official.join("trove.db"), "text, not a database ".repeat(400)).unwrap();
        copy_official(&f.data, Some(&f.cache));
        assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);
    }
}
