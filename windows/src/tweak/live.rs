use super::compass::{Group, Map, Position, Scan, Settings, Target, icon_file};
use super::directory;
use crate::{CURL, RELAY, hidden};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::Duration;

const RETRY: Duration = Duration::from_secs(2);
// Dungeons have no map data, so a missing map must not poll the server at the stream rate.
const MAP_RETRY: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Event {
    Position {
        position: Position,
    },
    Scan(Scan),
    Idle,
    #[serde(skip)]
    Configure {
        lang: String,
        choices: Settings,
    },
}

pub enum Update {
    Waiting(&'static str),
    Groups(Vec<Group>),
    Frame(f32, Vec<Target>),
}

// Closing the set also prevents a pending reconnect or icon task from spawning another curl.
pub struct Requests(Mutex<Option<Vec<Child>>>);

impl Requests {
    pub fn stopped(&self) -> bool {
        self.0.lock().unwrap().is_none()
    }

    fn run<T>(&self, args: &[&str], read: impl FnOnce(ChildStdout) -> Option<T>) -> Option<T> {
        let (id, stdout) = {
            let mut guard = self.0.lock().unwrap();
            let children = guard.as_mut()?;
            let mut child = hidden(Command::new(CURL).args(args))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            let id = child.id();
            let stdout = child.stdout.take().unwrap();
            children.push(child);
            (id, stdout)
        };
        let result = read(stdout);
        let mut guard = self.0.lock().unwrap();
        let children = guard.as_mut()?;
        let index = children.iter().position(|c| c.id() == id)?;
        let mut child = children.swap_remove(index);
        if result.is_none() {
            let _ = child.kill();
        }
        child.wait().ok()?.success().then_some(result)?
    }

    fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        self.run(&["-q", "-sf", "--compressed", "--max-time", "15", url], |mut stdout| {
            let mut bytes = vec![];
            stdout.read_to_end(&mut bytes).ok()?;
            Some(bytes)
        })
    }

    pub fn icon(&self, icon: &str) -> Option<Arc<gpui::Image>> {
        let file = icon_file(icon)?;
        let path = directory().map(|dir| dir.join("icons").join(file));
        let bytes = match path.as_ref().and_then(|p| std::fs::read(p).ok()) {
            Some(bytes) => bytes,
            None => {
                let url = format!("https://raw.githubusercontent.com/alt3ri/WW_Asset_Webp/refs/heads/main/{icon}.webp");
                let bytes = self.fetch(&url)?;
                if let Some(path) = path {
                    let _ = std::fs::create_dir_all(path.parent()?);
                    let _ = std::fs::write(path, &bytes);
                }
                bytes
            }
        };
        Some(Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Webp, bytes)))
    }

    fn stream(&self, session: String, tx: Sender<Event>) {
        let url = format!("{RELAY}/{session}/live");
        loop {
            self.run(&["-q", "-sNf", "--connect-timeout", "10", &url], |stdout| {
                for line in BufReader::new(stdout).lines() {
                    if let Some(json) = line.ok()?.strip_prefix("data:")
                        && let Ok(event) = serde_json::from_str(json)
                    {
                        tx.send(event).ok()?;
                    }
                }
                Some(())
            });
            if self.stopped() || tx.send(Event::Idle).is_err() {
                return;
            }
            thread::sleep(RETRY);
        }
    }
}

pub struct Live {
    tx: Sender<Event>,
    pub requests: Arc<Requests>,
    pub language: String,
}

impl Drop for Live {
    fn drop(&mut self) {
        let children = self.requests.0.lock().unwrap().take().unwrap();
        for mut child in children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Live {
    pub fn start(session: String, language: String, settings: Settings, demo: bool) -> (Self, Receiver<Update>) {
        let requests = Arc::new(Requests(Mutex::new(Some(vec![]))));
        let (tx, rx) = mpsc::channel();
        let (output, updates) = mpsc::channel();
        let live = Self { tx: tx.clone(), requests: requests.clone(), language: language.clone() };
        let worker = requests.clone();
        thread::spawn(move || process(worker, rx, output, language, settings));
        thread::spawn(move || {
            #[cfg(debug_assertions)]
            if demo {
                let start = std::time::Instant::now();
                loop {
                    let position = Position {
                        map_id: 8,
                        instance_id: 0,
                        x: -4000.,
                        y: 178000.,
                        z: 6000.,
                        yaw: -24. + start.elapsed().as_secs_f32() * 4.,
                    };
                    if requests.stopped() || tx.send(Event::Position { position }).is_err() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(140));
                }
            }
            if !demo {
                requests.stream(session, tx);
            }
        });
        (live, updates)
    }

    pub fn configure(&mut self, language: String, settings: &Settings) {
        self.language = language.clone();
        let _ = self.tx.send(Event::Configure { lang: language, choices: settings.clone() });
    }
}

fn process(requests: Arc<Requests>, rx: Receiver<Event>, output: Sender<Update>, mut language: String, mut settings: Settings) {
    let mut position = None;
    let mut scan = Scan::default();
    let mut map: Option<Map> = None;
    let mut map_id = 0;
    let mut remaining = vec![];
    let mut loaded = false;
    while !requests.stopped() {
        // Drain any scan or map switch received during a download before publishing markers.
        let next = if loaded || (position.is_some() && map.is_none()) {
            None
        } else if let Ok(event) = rx.recv() {
            Some(event)
        } else {
            return;
        };
        let before = position;
        let mut rebuild = std::mem::take(&mut loaded);
        for event in next.into_iter().chain(rx.try_iter()) {
            match event {
                Event::Position { position: p } => position = (p.map() != 0).then_some(p),
                Event::Idle => position = None,
                Event::Scan(s) => {
                    if scan != s {
                        scan = s;
                        rebuild = true;
                    }
                }
                Event::Configure { lang, choices } => {
                    if language != lang {
                        map = None;
                        language = lang;
                    }
                    settings = choices;
                    rebuild = true;
                }
            }
        }
        let Some(p) = position else {
            if before.is_some() {
                let _ = output.send(Update::Waiting(super::WAITING));
            }
            continue;
        };
        if p.map() != map_id {
            map_id = p.map();
            map = None;
        }
        if map.is_none() {
            let _ = output.send(Update::Waiting("Loading map…"));
            let url = format!("https://api-v2.encore.moe/api/{language}/map/{map_id}");
            map = requests.fetch(&url).and_then(|bytes| serde_json::from_slice(&bytes).ok());
            loaded = map.is_some();
            if !loaded {
                let _ = output.send(Update::Waiting("No map data here. Checking again soon."));
                thread::sleep(MAP_RETRY);
            }
            continue;
        }
        if before == position && !rebuild {
            continue;
        }
        let map = map.as_ref().unwrap();
        if rebuild || before.is_none() {
            let (groups, indices) = map.filters(map_id, &scan, &settings);
            remaining = indices;
            if output.send(Update::Groups(groups)).is_err() {
                return;
            }
        }
        if output.send(Update::Frame(p.yaw, map.nearby(&remaining, &p))).is_err() {
            return;
        }
    }
}
