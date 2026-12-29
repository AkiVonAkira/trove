// The fork has its own app identity, so it starts with an empty data folder. On its first
// start it takes a copy of the official app's index and previews. It only reads there.

use rusqlite::{params, Connection};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const OFFICIAL_ID: &str = "io.spoolr.trove";

/// A copy that failed leaves this file, so that a later start tries again.
const PENDING: &str = "trove.db.import-pending";

/// Copies the official app's index into `data` and its previews into `cache` when `data`
/// has no index yet. Tauri names both folders after the app's identifier, so the official
/// ones sit beside ours. After a failed copy the app starts with an empty index, and each
/// later start tries again until the copy succeeds or our index holds something.
pub fn copy_official(data: &Path, cache: Option<&Path>) {
    let thumbs = cache.map(|c| (c.with_file_name(OFFICIAL_ID).join("thumbs"), c.join("thumbs")));
    match copy_from(&data.with_file_name(OFFICIAL_ID), thumbs, data) {
        Ok(true) => eprintln!("[first start] copied the official app's library list"),
        Ok(false) => {}
        Err(e) => {
            eprintln!("[first start] could not copy the official app's library list: {e}");
            if let Err(e) = fs::OpenOptions::new().create(true).append(true).open(data.join(PENDING)) {
                eprintln!("[first start] the next start will not try again: {e}");
            }
        }
    }
}

fn copy_from(official: &Path, thumbs: Option<(PathBuf, PathBuf)>, data: &Path) -> io::Result<bool> {
    let ours = data.join("trove.db");
    let theirs = official.join("trove.db");
    let pending = data.join(PENDING);
    // Two starts at once must not both replace our index, so one waits here for the other.
    let retry = match fs::File::open(&pending) {
        Ok(marker) => {
            marker.lock()?;
            Some(marker)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let replace = ours.try_exists()?;
    if replace {
        if retry.is_none() {
            return Ok(false);
        }
        if holds_something(&ours).map_err(io::Error::other)? {
            remove(&pending)?;
            return Ok(false);
        }
    }
    if !theirs.try_exists()? {
        return Ok(false);
    }
    if replace && !close_wal(&ours)? {
        return Ok(false);
    }

    let staged = data.join(format!("trove.db.copying.{}", std::process::id()));
    let published = stage(&theirs, thumbs, &staged).and_then(|()| {
        if replace { fs::rename(&staged, &ours).map(|()| true) } else { publish(&staged, &ours) }
    });
    discard(&staged)?;
    let copied = published?;
    remove(&pending)?;
    Ok(copied)
}

fn stage(theirs: &Path, thumbs: Option<(PathBuf, PathBuf)>, staged: &Path) -> io::Result<()> {
    copy_index(theirs, staged)?;
    if let Some((from, to)) = thumbs {
        // A preview that did not come over is rendered again, so it never stops the copy.
        if let Err(e) = copy_files(&from, &to) {
            eprintln!("[first start] some previews were not copied: {e}");
        }
        point_thumbs_at(staged, &from, &to).map_err(io::Error::other)?;
    }
    Ok(())
}

/// Puts the finished copy in place, so a start that was cut short copies again. Returns false when another start already has an index
/// there. A rename would replace that index on Linux and macOS, so this links instead.
fn publish(staged: &Path, ours: &Path) -> io::Result<bool> {
    match fs::hard_link(staged, ours) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            if ours.try_exists()? {
                return Ok(false);
            }
            fs::rename(staged, ours).map(|()| true)
        }
        Err(e) => Err(e),
    }
}

fn holds_something(ours: &Path) -> rusqlite::Result<bool> {
    let conn = Connection::open(ours)?;
    for table in ["libraries", "printers"] {
        let exists: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |r| r.get(0),
        )?;
        if exists && conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {table})"), [], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Folds our index into one file, so a copy can replace it. SQLite refuses while another
/// connection is open, so false means that a running Trove uses it.
fn close_wal(ours: &Path) -> io::Result<bool> {
    let conn = Connection::open(ours).map_err(io::Error::other)?;
    conn.busy_timeout(Duration::ZERO).map_err(io::Error::other)?;
    match conn.pragma_update(None, "journal_mode", "DELETE") {
        Ok(()) => Ok(true),
        Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => Ok(false),
        Err(e) => Err(io::Error::other(e)),
    }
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
        remove(&beside(staged, suffix))?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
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

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.retain(|n| !n.ends_with("-wal") && !n.ends_with("-shm"));
        names.sort();
        names
    }

    /// A first start that could not read the official index, after which the app made an
    /// empty one of its own. The official index is sound again when this returns.
    fn failed_first_start(f: &Folders) {
        fs::write(f.official.join("trove.db"), "text, not a database ".repeat(400)).unwrap();
        copy_official(&f.data, Some(&f.cache));
        assert_eq!(files(&f.data), [PENDING]);
        drop(crate::db::open(&f.data.join("trove.db")).unwrap());
        fs::remove_file(f.official.join("trove.db")).unwrap();
        add_model(&crate::db::open(&f.official.join("trove.db")).unwrap(), "official", Path::new(""));
    }

    fn ids(f: &Folders) -> Vec<String> {
        thumbs(f).into_iter().map(|(id, _)| id).collect()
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
        assert_eq!(files(&f.data), ["trove.db"]);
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

        assert_eq!(ids(&f), ["first", "ours"]);
    }

    #[test]
    fn a_copy_that_was_cut_short_is_made_again() {
        let f = folders("cut_short");
        add_model(&crate::db::open(&f.official.join("trove.db")).unwrap(), "one", Path::new(""));
        let staged = f.data.join(format!("trove.db.copying.{}", std::process::id()));
        fs::write(&staged, "half a copy").unwrap();
        fs::write(beside(&staged, "-wal"), "half a log").unwrap();

        copy_official(&f.data, Some(&f.cache));

        assert_eq!(thumbs(&f).len(), 1);
    }

    #[test]
    fn of_two_copies_published_in_turn_the_first_stays() {
        let f = folders("two_starts");
        let ours = f.data.join("trove.db");
        fs::write(f.data.join("one"), "first").unwrap();
        fs::write(f.data.join("two"), "second").unwrap();

        assert!(publish(&f.data.join("one"), &ours).unwrap());
        assert!(!publish(&f.data.join("two"), &ours).unwrap());

        assert_eq!(fs::read_to_string(&ours).unwrap(), "first");
    }

    #[test]
    fn without_an_official_index_nothing_is_made() {
        let f = folders("nothing");
        copy_official(&f.data, Some(&f.cache));
        assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);
    }

    #[test]
    fn a_failed_copy_is_made_again_by_a_later_start() {
        let f = folders("retried");
        failed_first_start(&f);

        copy_official(&f.data, Some(&f.cache));

        assert_eq!(files(&f.data), ["trove.db"]);
        assert_eq!(ids(&f), ["official"]);
    }

    #[test]
    fn a_retry_never_discards_an_index_with_a_library_or_a_printer() {
        for (test, add) in [
            ("library", "INSERT INTO libraries(id,name,type,path) VALUES ('own','Own','local','/own')"),
            ("printer", "CREATE TABLE IF NOT EXISTS printers (id TEXT PRIMARY KEY, name TEXT NOT NULL, url TEXT UNIQUE NOT NULL, credential TEXT);
              INSERT INTO printers VALUES ('own','Own','http://printer',NULL)"),
        ] {
            let f = folders(test);
            failed_first_start(&f);
            crate::db::open(&f.data.join("trove.db")).unwrap().execute_batch(add).unwrap();

            copy_official(&f.data, Some(&f.cache));

            assert_eq!(files(&f.data), ["trove.db"]);
            assert!(holds_something(&f.data.join("trove.db")).unwrap());
            assert!(ids(&f).is_empty());
        }
    }

    #[test]
    fn a_retry_leaves_an_index_that_a_running_app_has_open() {
        let f = folders("in_use");
        failed_first_start(&f);
        let running = crate::db::open(&f.data.join("trove.db")).unwrap();

        copy_official(&f.data, Some(&f.cache));

        assert_eq!(files(&f.data), ["trove.db", PENDING]);
        add_model(&running, "ours", Path::new(""));
        assert_eq!(ids(&f), ["ours"]);
    }
}
