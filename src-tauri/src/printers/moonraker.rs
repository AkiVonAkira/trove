use super::history::Job;
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{blocking::Client, header::HeaderValue, redirect, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::error::Error;
use std::io::Read;
use std::time::Duration;

pub(super) const PAGE_SIZE: usize = 100;

pub fn base_url(value: &str) -> Result<Url, String> {
    let mut url = Url::parse(value.trim()).map_err(|_| "Enter a full HTTP or HTTPS base URL.")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use HTTP or HTTPS without credentials, query or fragment.".into());
    }
    url.path_segments_mut()
        .map_err(|_| "Invalid URL")?
        .pop_if_empty()
        .push("");
    Ok(url)
}

pub struct Moonraker {
    base: Url,
    http: Client,
    key: Option<HeaderValue>,
}

#[derive(Deserialize)]
struct Envelope<T> {
    result: T,
}

#[derive(Deserialize)]
struct ServerInfo {
    moonraker_version: String,
}
#[derive(Deserialize)]
struct PrinterInfo {
    software_version: String,
    hostname: String,
}
#[derive(Deserialize)]
struct Query {
    status: Objects,
}
#[derive(Deserialize)]
struct Objects {
    print_stats: Stats,
    virtual_sdcard: Option<Progress>,
    display_status: Option<Progress>,
}
#[derive(Deserialize)]
struct Progress {
    progress: Option<f64>,
}
#[derive(Deserialize)]
struct Stats {
    state: String,
    filename: String,
    print_duration: f64,
    #[serde(default)]
    message: String,
}
#[derive(Deserialize)]
struct History {
    jobs: Vec<Job>,
}
#[derive(Deserialize)]
struct Thumbnail {
    width: u32,
    thumbnail_path: String,
}

#[derive(Serialize, Clone, Default, PartialEq)]
pub struct Status {
    pub state: String,
    pub filename: String,
    pub elapsed: f64,
    pub progress: f64,
    pub message: String,
    #[serde(skip)]
    pub terminal: bool,
}

impl Status {
    pub fn active(&self) -> bool {
        matches!(self.state.as_str(), "printing" | "paused")
    }
}

fn request_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return "Moonraker timed out after 5 seconds.".into();
    }
    let error = error.without_url();
    let mut cause: &dyn Error = &error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

impl Moonraker {
    pub fn new(base: Url, key: Option<&str>) -> Result<Self, String> {
        let key = key
            .map(|value| {
                let mut header =
                    HeaderValue::from_str(value).map_err(|_| "Invalid API key header.")?;
                header.set_sensitive(true);
                Ok::<_, String>(header)
            })
            .transpose()?;
        static PROVIDER: std::sync::Once = std::sync::Once::new();
        PROVIDER.call_once(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
        });
        let http = Client::builder()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(request_error)?;
        Ok(Self { base, http, key })
    }

    fn get(&self, url: Url, limit: u64) -> Result<Vec<u8>, String> {
        let mut request = self.http.get(url);
        if let Some(key) = &self.key {
            request = request.header("X-Api-Key", key);
        }
        let response = request.send().map_err(request_error)?;
        if !response.status().is_success() {
            return Err(format!("Moonraker returned HTTP {}", response.status()));
        }
        let mut bytes = vec![];
        response
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > limit {
            return Err("Moonraker response too large.".into());
        }
        Ok(bytes)
    }

    fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        self.read_json(self.base.join(path).map_err(|e| e.to_string())?)
    }

    fn read_json<T: DeserializeOwned>(&self, url: Url) -> Result<T, String> {
        let bytes = self.get(url, 16 * 1024 * 1024)?;
        serde_json::from_slice::<Envelope<T>>(&bytes)
            .map(|v| v.result)
            .map_err(|e| {
                format!(
                    "Invalid Moonraker response at line {}, column {}.",
                    e.line(),
                    e.column()
                )
            })
    }

    pub fn test(&self) -> Result<String, String> {
        let server: ServerInfo = self.json("server/info")?;
        let printer: PrinterInfo = self.json("printer/info")?;
        Ok(format!(
            "{} · Moonraker {} · Klipper {}",
            printer.hostname, server.moonraker_version, printer.software_version
        ))
    }

    pub fn status(&self) -> Result<Status, String> {
        let query: Query =
            self.json("printer/objects/query?print_stats&virtual_sdcard&display_status")?;
        let Objects {
            print_stats,
            virtual_sdcard,
            display_status,
        } = query.status;
        let progress = virtual_sdcard
            .and_then(|s| s.progress)
            .filter(|p| *p > 0.0)
            .or_else(|| display_status.and_then(|s| s.progress))
            .unwrap_or_default();
        let state = match print_stats.state.as_str() {
            "printing" | "paused" | "error" => print_stats.state.clone(),
            _ => "idle".into(),
        };
        Ok(Status {
            state,
            terminal: matches!(
                print_stats.state.as_str(),
                "complete" | "cancelled" | "error"
            ),
            filename: print_stats.filename,
            elapsed: print_stats.print_duration,
            progress: progress.clamp(0.0, 1.0),
            message: print_stats.message,
        })
    }

    pub fn history(&self, start: usize) -> Result<Vec<Job>, String> {
        let page: History = self.json(&format!(
            "server/history/list?limit={PAGE_SIZE}&start={start}&order=desc"
        ))?;
        Ok(page.jobs)
    }

    pub fn thumbnail(&self, filename: &str) -> Result<String, String> {
        let mut url = self
            .base
            .join("server/files/thumbnails")
            .map_err(|e| e.to_string())?;
        url.query_pairs_mut().append_pair("filename", filename);
        let thumbs: Vec<Thumbnail> = self.read_json(url)?;
        let path = thumbs
            .into_iter()
            .max_by_key(|t| t.width)
            .ok_or("No thumbnail")?
            .thumbnail_path;
        let mut url = self
            .base
            .join("server/files/gcodes/")
            .map_err(|e| e.to_string())?;
        {
            let mut segments = url.path_segments_mut().map_err(|_| "Invalid URL")?;
            segments.pop_if_empty();
            for component in path.split('/') {
                if matches!(component, "" | "." | "..") || component.contains('\\') {
                    return Err("Invalid thumbnail path".into());
                }
                segments.push(component);
            }
        }
        let bytes = self.get(url, 2 * 1024 * 1024)?;
        let mime = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => "png",
            Ok(image::ImageFormat::Jpeg) => "jpeg",
            Ok(image::ImageFormat::WebP) => "webp",
            _ => return Err("Unsupported thumbnail".into()),
        };
        Ok(format!(
            "data:image/{mime};base64,{}",
            STANDARD.encode(bytes)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn only_gets_moonraker_data() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = base_url(&format!("http://{}/print", server.local_addr().unwrap())).unwrap();
        let token = uuid::Uuid::new_v4().to_string();
        let client = Moonraker::new(base, Some(&token)).unwrap();
        let listener = std::thread::spawn(move || {
            for (path, body) in [
                ("server/info", r#"{"result":{"moonraker_version":"0.9"}}"#),
                (
                    "printer/info",
                    r#"{"result":{"software_version":"0.13","hostname":"Workshop"}}"#,
                ),
                (
                    "printer/objects/query?print_stats&virtual_sdcard&display_status",
                    r#"{"result":{"status":{"print_stats":{"state":"printing","filename":"Shelf A.gcode","print_duration":91,"total_duration":120,"filament_used":240,"message":"","info":{}},"virtual_sdcard":{"progress":0.4},"display_status":{"progress":0.3}}}}"#,
                ),
                (
                    "server/history/list?limit=100&start=0&order=desc",
                    r#"{"result":{"count":1,"jobs":[{"job_id":"000005","filename":"Tray.gcode","status":"completed","start_time":1700000000.5,"print_duration":251,"filament_used":892.2,"metadata":{"filament_weight_total":2.4}}]}}"#,
                ),
                (
                    "server/files/thumbnails?filename=Shelf+A.gcode",
                    r#"{"result":[{"width":128,"thumbnail_path":".thumbs/Shelf A.png"}]}"#,
                ),
                ("server/files/gcodes/.thumbs/Shelf%20A.png", ""),
            ] {
                let (mut socket, _) = server.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines().map(|l| l.unwrap());
                assert_eq!(lines.next().unwrap(), format!("GET /print/{path} HTTP/1.1"));
                assert!(lines
                    .take_while(|line| !line.is_empty())
                    .any(|line| line.eq_ignore_ascii_case(&format!("x-api-key: {token}"))));
                let bytes = if body.is_empty() {
                    &b"\x89PNG\r\n\x1a\n"[..]
                } else {
                    body.as_bytes()
                };
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                socket.write_all(bytes).unwrap();
            }
        });
        assert_eq!(
            client.test().unwrap(),
            "Workshop · Moonraker 0.9 · Klipper 0.13"
        );
        let status = client.status().unwrap();
        assert_eq!(status.progress, 0.4);
        assert!(status.active());
        let job = client.history(0).unwrap().pop().unwrap();
        assert_eq!(job.filament_used, 892.2);
        assert_eq!(job.metadata.unwrap().filament_weight_total, Some(2.4));
        assert!(client
            .thumbnail(&status.filename)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        listener.join().unwrap();
    }
}
