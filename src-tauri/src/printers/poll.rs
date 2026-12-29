use super::*;
use history::{Candidates, Job};
use moonraker::PAGE_SIZE;
use std::collections::HashSet;
use std::time::Duration;

fn due(last: Option<Duration>, visible: bool, focused: bool) -> bool {
    last.is_none_or(|age| age.as_secs() >= if visible && focused { 5 } else { 60 })
}

fn job_ended(previous: &Status, now: &Status) -> bool {
    let replaced = previous.filename != now.filename || now.elapsed < previous.elapsed;
    (previous.active() && (!now.active() || replaced))
        || (now.terminal && (!previous.terminal || replaced || previous.elapsed != now.elapsed))
}

pub fn start(app: &AppHandle, config: Config) {
    let (refresh, rx) = mpsc::sync_channel(1);
    let id = config.id.clone();
    let app = app.clone();
    let generation = Uuid::new_v4();
    {
        let fleet = app.state::<Fleet>();
        let mut workers = fleet.0.lock().unwrap();
        let last_poll = workers.get(&id).and_then(|w| w.last_poll);
        workers.insert(
            id,
            Worker {
                config: config.clone(),
                live: Live::default(),
                refresh,
                last_poll,
                generation,
            },
        );
    }
    spawn(app, config, generation, rx);
}

pub(super) fn spawn(app: AppHandle, config: Config, generation: Uuid, rx: mpsc::Receiver<()>) {
    std::thread::spawn(move || {
        let task = Task {
            app,
            id: config.id.clone(),
            generation,
        };
        let client = base_url(&config.url)
            .and_then(|url| Moonraker::new(url, config.key.read()?.as_deref()));
        match client {
            Ok(client) => task.run(client, rx),
            Err(message) => task.update(|live| {
                drop(rx);
                live.status = Status {
                    state: "error".into(),
                    message,
                    ..Status::default()
                }
            }),
        }
    });
}

fn sync_pages(
    mut page: Vec<Job>,
    mut fetch: impl FnMut(usize) -> Result<Vec<Job>>,
    mut apply: impl FnMut(&[Job]) -> Result<bool>,
) -> Result<()> {
    const MAX_PAGES: usize = 50;
    let mut starts = HashSet::new();
    while let Some(first) = page.first() {
        if !starts.insert(first.job_id.clone()) {
            return Err("Moonraker repeated a history page.".into());
        }
        if page.len() > PAGE_SIZE {
            return Err("Moonraker exceeded the requested history page size.".into());
        }
        if !apply(&page)? || page.len() < PAGE_SIZE {
            break;
        }
        if starts.len() == MAX_PAGES {
            return Err(format!(
                "History limited to the most recent {} jobs.",
                MAX_PAGES * PAGE_SIZE
            ));
        }
        page = fetch(starts.len() * PAGE_SIZE)?;
    }
    Ok(())
}

struct Task {
    app: AppHandle,
    id: String,
    generation: Uuid,
}

impl Task {
    fn current<T>(&self, f: impl FnOnce(&mut Worker) -> T) -> Option<T> {
        let fleet = self.app.state::<Fleet>();
        let mut workers = fleet.0.lock().ok()?;
        let worker = workers.get_mut(&self.id)?;
        (worker.generation == self.generation).then(|| f(worker))
    }

    fn update(&self, f: impl FnOnce(&mut Live)) {
        if self.current(|w| f(&mut w.live)).is_some() {
            let _ = self.app.emit("printers-changed", ());
        }
    }

    fn history(&self, client: &Moonraker, full: bool) -> Result<()> {
        let page = client.history(0)?;
        if page.is_empty() {
            return Ok(());
        }
        let path = database(&self.app, |db| Ok(db.path().unwrap_or_default().to_owned()))?;
        let index = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
        index
            .busy_timeout(Duration::from_millis(250))
            .map_err(|e| e.to_string())?;
        let names = Candidates::read(&index).map_err(|e| e.to_string())?;
        sync_pages(
            page,
            |start| client.history(start),
            |page| {
                if self.current(|_| ()).is_none() {
                    return Ok(false);
                }
                if database(&self.app, |db| history::merge(db, &self.id, page, &names))? {
                    let _ = self.app.emit("dataset-changed", ());
                }
                Ok(full)
            },
        )
    }

    fn run(&self, client: Moonraker, rx: mpsc::Receiver<()>) {
        let mut previous = Status::default();
        let mut refresh = true;
        let mut disconnected = false;
        loop {
            let window = self.app.get_webview_window("main");
            let visible = window.as_ref().is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true)
            });
            let focused = window
                .as_ref()
                .is_some_and(|w| w.is_focused().unwrap_or(false));
            let Some(poll) = self.current(|worker| {
                let ready = due(worker.last_poll.map(|t| t.elapsed()), visible, focused);
                if ready {
                    worker.last_poll = Some(Instant::now());
                }
                ready
            }) else {
                return;
            };
            let mut ended = false;
            if poll {
                match client.status() {
                    Ok(status) => {
                        ended = job_ended(&previous, &status);
                        let changed = previous.active() != status.active()
                            || previous.filename != status.filename
                            || ended;
                        if previous != status || disconnected {
                            self.update(|live| {
                                live.status = status.clone();
                                if changed {
                                    live.thumbnail = None;
                                }
                            });
                        }
                        if changed && status.active() && self.current(|_| ()).is_some() {
                            let thumbnail = client.thumbnail(&status.filename).ok();
                            self.update(|live| live.thumbnail = thumbnail);
                        }
                        previous = status;
                        refresh |= disconnected;
                        disconnected = false;
                    }
                    Err(message) => {
                        disconnected = true;
                        self.update(|live| {
                            let state = if message.starts_with("Moonraker returned HTTP") {
                                "error"
                            } else {
                                "offline"
                            };
                            live.status = Status {
                                state: state.into(),
                                message,
                                ..Status::default()
                            };
                        })
                    }
                }
            }
            if (refresh || ended) && self.current(|_| ()).is_some() {
                self.update(|live| live.refreshing = true);
                let error = self.history(&client, refresh).err();
                self.update(|live| {
                    live.refreshing = false;
                    live.history_error = error;
                });
                let _ = self.app.emit("printer-jobs-changed", ());
                refresh = false;
            }
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(()) => refresh = true,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
    }
}

#[test]
fn poll_schedule() {
    assert!(due(None, false, false));
    for (visible, focused, seconds) in [
        (true, true, 5),
        (false, true, 60),
        (true, false, 60),
        (false, false, 60),
    ] {
        let period = Duration::from_secs(seconds);
        assert!(!due(
            Some(period - Duration::from_millis(1)),
            visible,
            focused
        ));
        assert!(due(Some(period), visible, focused));
    }
}

#[test]
fn detects_completion_between_background_polls() {
    let printing = Status {
        state: "printing".into(),
        filename: "Vase.gcode".into(),
        elapsed: 10.,
        ..Status::default()
    };
    let paused = Status {
        state: "paused".into(),
        ..printing.clone()
    };
    let done = Status {
        state: "idle".into(),
        terminal: true,
        elapsed: 60.,
        ..printing.clone()
    };
    assert!(!job_ended(&printing, &paused));
    assert!(job_ended(&paused, &done));
    assert!(!job_ended(&done, &done));
    assert!(job_ended(&Status::default(), &done));
    let restarted = Status {
        elapsed: 2.,
        ..printing.clone()
    };
    assert!(job_ended(&printing, &restarted));
}

#[cfg(test)]
fn page(start: usize) -> Vec<Job> {
    (start..start + 100)
        .map(|id| Job {
            job_id: id.to_string(),
            filename: String::new(),
            status: "completed".into(),
            start_time: 0.,
            print_duration: 0.,
            filament_used: 0.,
            metadata: None,
        })
        .collect()
}

#[test]
fn stops_alternating_history_pages() {
    let mut applied = Vec::new();
    let result = sync_pages(
        page(0),
        |start| {
            assert!(start <= 200);
            Ok(page(start % 200))
        },
        |jobs| {
            applied.push(jobs[0].job_id.clone());
            Ok(true)
        },
    );
    assert_eq!(applied, ["0", "100"]);
    assert_eq!(result.unwrap_err(), "Moonraker repeated a history page.");
}

#[test]
fn bounds_full_history_sync() {
    let mut count = 0;
    let result = sync_pages(
        page(0),
        |start| {
            assert!(start < 5000);
            Ok(page(start))
        },
        |jobs| {
            count += jobs.len();
            Ok(true)
        },
    );
    assert_eq!(count, 5000);
    assert!(result.is_err());
}
