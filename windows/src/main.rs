#![cfg_attr(windows, windows_subsystem = "windows")]

use gpui::{
    App, Application, Bounds, Context, FontWeight, Hsla, ScrollHandle, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
static TRACKER: &[u8] = include_bytes!("../tracker/map-tracker.exe.gz");
#[cfg(windows)]
fn tracker_len() -> u64 { u32::from_le_bytes(TRACKER[TRACKER.len() - 4..].try_into().unwrap()) as u64 }
const RELAY: &str = "https://api-v2.encore.moe/api/map-relay";
const SITE: &str = "https://encore.moe";
const VERSION: &str = "1.0.10";
const UPDATE_API: &str = "https://api-v2.encore.moe/api/tracker-update";
const RELEASES: &str = "https://github.com/encore2moe/encore-tracker/releases/latest";
const CURL: &str = if cfg!(windows) { "curl.exe" } else { "curl" };
#[cfg(not(windows))]
const TRACKER_BIN: &str = "map-tracker-linux-amd64";

const PAGE: u32 = 0x0b0b0d;
const SURFACE: u32 = 0x131316;
const BORDER: u32 = 0x2c2c33;
const TEXT: u32 = 0xecedef;
const SECONDARY: u32 = 0xb8b8c2;
const MUTED: u32 = 0x9b9ba7;
const PRIMARY: u32 = 0x3b82f6;
const ACTION: u32 = 0x2563eb;
const ACTION_HOVER: u32 = 0x1d4ed8;
const LINK: u32 = 0x93c5fd;
const ERROR: u32 = 0xfca5a5;
const RAISED: u32 = 0x1a1a1f;
const CONTROL_BORDER: u32 = 0x62626d;
const BODY: &str = if cfg!(windows) { "Segoe UI" } else { "DejaVu Sans" };
const MONO: &str = if cfg!(windows) { "Cascadia Mono" } else { "DejaVu Sans Mono" };

#[derive(Deserialize)]
struct GameLanguage {
    code: String,
    name: String,
    labels: HashMap<String, String>,
}

impl GameLanguage {
    fn label<'a>(&'a self, name: &'a str) -> &'a str {
        self.labels.get(name).map_or(name, String::as_str)
    }
}

#[derive(Deserialize, Default, Clone)]
struct Status {
    packets: i64,
    done: HashMap<String, bool>,
    error: String,
    checklist: Vec<String>,
    extras: Vec<String>,
    endgame: Vec<String>,
    uid: i64,
    name: String,
    #[serde(rename = "towerClears")]
    tower_clears: Option<TowerClears>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TowerClears {
    count: usize,
    latest_duration_ms: Option<u64>,
    #[serde(default)]
    areas: Vec<TowerClearArea>,
}

#[derive(Deserialize, Clone)]
struct TowerClearArea {
    difficulty: Option<u32>,
    area: Option<u32>,
    floors: Vec<TowerClearFloor>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct TowerClearFloor {
    floor_id: u32,
    floor: Option<u32>,
    duration_ms: Option<u64>,
    finished_at: u64,
}

fn clear_duration(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl TowerClears {
    fn label(&self) -> String {
        let floors = if self.count == 1 { "floor" } else { "floors" };
        let mut label = format!("ToA clear times recorded for {} {floors}", self.count);
        if let Some(ms) = self.latest_duration_ms {
            label.push_str(&format!(" · Last clear {}", clear_duration(ms)));
        }
        label
    }
}

impl TowerClearFloor {
    fn time(&self) -> String {
        if let Some(ms) = self.duration_ms {
            return clear_duration(ms);
        }
        let seconds = self.finished_at / 1000 % 86400;
        format!("{:02}:{:02}:{:02} UTC", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }
}

fn session_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("operating system RNG");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fetch_status(session: &str) -> Option<Status> {
    let url = format!("{RELAY}/{session}/status?version={VERSION}");
    let out = hidden(Command::new(CURL).args(["-sf", "--max-time", "5", &url])).output().ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

fn fetch_update() -> Option<String> {
    let url = format!("{UPDATE_API}?version={VERSION}");
    let out = hidden(Command::new(CURL).args(["-sf", "--max-time", "5", &url])).output().ok()?;
    let response = std::str::from_utf8(&out.stdout).ok()?.trim();
    (out.status.success() && response.split('.').count() == 3 && response.split('.').all(|part| part.parse::<u32>().is_ok()))
        .then(|| response.to_owned())
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

#[cfg(windows)]
fn npcap_ok() -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Path::new(&root).join(r"System32\Npcap\wpcap.dll").exists()
}

#[cfg(windows)]
fn install_npcap(dir: &Path) -> Result<(), String> {
    let page = hidden(Command::new(CURL).args(["-sL", "https://npcap.com/"])).output().map_err(|e| e.to_string())?;
    let page = String::from_utf8_lossy(&page.stdout);
    let name = page
        .split("dist/")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .find(|s| s.starts_with("npcap-") && s.ends_with(".exe"))
        .unwrap_or("npcap-1.90.exe")
        .to_string();
    let exe = dir.join(&name);
    let url = format!("https://npcap.com/dist/{name}");
    let ok = hidden(Command::new(CURL).args(["-sfL", "-o"]).arg(&exe).arg(&url)).status().map_err(|e| e.to_string())?;
    if !ok.success() {
        return Err(format!("Could not download {url}. Press Start capture to try again."));
    }
    let run = format!("Start-Process -Verb RunAs -Wait -FilePath '{}'", exe.display());
    let _ = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", &run])).status();
    if npcap_ok() { Ok(()) } else { Err("Npcap was not installed. Press Start capture to try again.".into()) }
}

struct Tracker {
    child: Option<Child>,
    #[cfg(windows)]
    want: bool, // start once Npcap finishes installing
    #[cfg(windows)]
    installing: Arc<AtomicBool>,
    status: Option<Status>,
    tower_expanded: bool,
    body_scroll: ScrollHandle,
    update_version: Option<String>,
    started_at: Option<Instant>,
    last_log: Arc<Mutex<String>>,
    link_note: Arc<Mutex<String>>,
    session: String,
    languages: Vec<GameLanguage>,
    language_index: Option<usize>,
    show_languages: bool,
}

impl Tracker {
    #[cfg(windows)]
    fn prepare_tracker(&mut self) -> Option<PathBuf> {
        // LOCALAPPDATA, not %TEMP%: temp cleaners can leave the old folder pending delete, and then nothing can be created in it.
        let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("encore-tracker");
        let exe = dir.join("map-tracker.exe");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            *self.last_log.lock().unwrap() = format!("cannot create {}: {e}", dir.display());
            return None;
        }
        self.want = !npcap_ok();
        if self.want {
            if !self.installing.swap(true, Ordering::SeqCst) {
                let (log, flag) = (self.last_log.clone(), self.installing.clone());
                *log.lock().unwrap() = "Downloading Npcap, the capture driver.".into();
                std::thread::spawn(move || {
                    *log.lock().unwrap() = install_npcap(&dir).err().unwrap_or_else(|| "Npcap installed.".into());
                    flag.store(false, Ordering::SeqCst);
                });
            }
            return None;
        }
        if std::fs::metadata(&exe).map(|m| m.len()).ok() != Some(tracker_len()) {
            let unpack = std::fs::File::create(&exe).and_then(|mut f| std::io::copy(&mut flate2::read::GzDecoder::new(TRACKER), &mut f));
            if let Err(e) = unpack {
                *self.last_log.lock().unwrap() = format!("cannot unpack tracker to {}: {e}", exe.display());
                return None;
            }
        }
        Some(exe)
    }

    #[cfg(not(windows))]
    fn prepare_tracker(&mut self) -> Option<PathBuf> {
        match std::env::current_exe() {
            Ok(app) => {
                let exe = app.with_file_name(TRACKER_BIN);
                if exe.is_file() {
                    return Some(exe);
                }
                *self.last_log.lock().unwrap() = format!("Place {TRACKER_BIN} next to encore-tracker, then click Start capture.");
            }
            Err(e) => *self.last_log.lock().unwrap() = format!("Cannot locate encore-tracker: {e}"),
        }
        None
    }

    fn start(&mut self) {
        self.last_log.lock().unwrap().clear();
        let Some(exe) = self.prepare_tracker() else {
            return;
        };
        let mut cmd = Command::new(&exe);
        hidden(&mut cmd)
            .args(["-ui=false", "-stdin-exit", "-relay", RELAY, "-relay-session", &self.session])
            .current_dir(exe.parent().unwrap())
            .stdin(Stdio::piped()) // The tracker exits when its stdin closes.
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        match cmd.spawn() {
            Ok(mut child) => {
                let log = self.last_log.clone();
                let stderr = child.stderr.take().unwrap();
                std::thread::spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        *log.lock().unwrap() = line.get(20..).unwrap_or(&line).to_string();
                    }
                });
                self.child = Some(child);
                self.started_at = Some(Instant::now());
            }
            Err(e) => *self.last_log.lock().unwrap() = format!("cannot start tracker: {e}"),
        }
    }

    fn stop(&mut self) {
        #[cfg(windows)]
        {
            self.want = false;
        }
        self.last_log.lock().unwrap().clear();
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.status = None;
        self.started_at = None;
    }

    fn running(&mut self) -> bool {
        match &mut self.child {
            Some(c) => c.try_wait().ok().flatten().is_none(),
            None => false,
        }
    }
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn panel(title: &str, aside: Option<String>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .p_6()
        .bg(color(SURFACE))
        .border_1()
        .border_color(color(BORDER))
        .rounded(px(4.))
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .pb_4()
                .mb_2()
                .border_b_1()
                .border_color(color(BORDER))
                .child(div().text_xl().font_weight(FontWeight::MEDIUM).child(title.to_string()))
                .children(aside.map(|a| div().text_xs().text_color(color(MUTED)).font_family(MONO).child(a))),
        )
}

fn row(label: &str, value: impl IntoElement, last: bool) -> impl IntoElement {
    let r = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .py_3()
        .child(div().text_color(color(MUTED)).child(label.to_string()))
        .child(value);
    if last { r } else { r.border_b_1().border_color(color(BORDER)) }
}

fn tower_times(clears: Option<&TowerClears>) -> gpui::Div {
    let section = div().mt_3().pt_3().border_t_1().border_color(color(BORDER));
    let Some(clears) = clears.filter(|clears| !clears.areas.is_empty()) else {
        let note = clears.map_or_else(
            || "Keep capture running through a Tower clear to record its time.".to_string(),
            TowerClears::label,
        );
        return section.text_xs().text_color(color(MUTED)).child(note);
    };
    let difficulty = clears.areas.iter().find_map(|area| area.difficulty);
    let mixed = clears.areas.iter().filter_map(|area| area.difficulty).any(|value| Some(value) != difficulty);
    let label = if clears.count == 1 { "floor" } else { "floors" };
    section.flex().flex_col().gap_2().child(
        div().flex().justify_between().items_center()
            .child(div().font_weight(FontWeight::MEDIUM).child("ToA clear times"))
            .child(div().text_xs().font_family(MONO).text_color(color(MUTED)).child(format!("{} {label}", clears.count))),
    ).child(
        div().flex().flex_wrap().gap_2().children(clears.areas.iter().map(|area| {
            let title = match (area.area, area.difficulty) {
                (Some(number), Some(level)) if mixed => format!("Difficulty {level} · Tower {number}"),
                (Some(number), _) => format!("Tower {number}"),
                _ => "Other floors".to_string(),
            };
            div().flex_1().min_w(px(148.)).flex().flex_col().rounded(px(4.)).bg(color(RAISED)).px_3().py_2()
                .child(div().font_weight(FontWeight::MEDIUM).pb_1().child(title))
                .children(area.floors.iter().map(|floor| {
                    let label = floor.floor.map_or_else(|| format!("Floor #{}", floor.floor_id), |number| format!("Floor {number}"));
                    div().flex().justify_between().gap_2().py_1()
                        .child(div().text_color(color(MUTED)).child(label))
                        .child(div().font_family(MONO).text_color(color(LINK)).child(floor.time()))
                }))
        })),
    )
}

fn received(on: bool) -> impl IntoElement {
    div()
        .text_xs()
        .font_family(MONO)
        .text_color(color(if on { LINK } else { MUTED }))
        .child(if on { "received" } else { "waiting" })
}

fn chip(name: &str, on: bool) -> gpui::Div {
    div()
        .flex()
        .gap_2()
        .items_center()
        .px_3()
        .py_1()
        .bg(color(RAISED))
        .border_1()
        .border_color(color(if on { PRIMARY } else { BORDER }))
        .rounded(px(4.))
        .text_color(color(if on { TEXT } else { MUTED }))
        .child(name.to_string())
        .child(div().text_xs().font_family(MONO).child(if on { "✓" } else { "–" }))
}

fn chips(title: &str, note: &str, items: impl IntoIterator<Item = impl IntoElement>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_4()
        .child(
            div()
                .flex()
                .gap_2()
                .text_sm()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.to_string()))
                .child(div().text_color(color(MUTED)).child(note.to_string())),
        )
        .child(div().flex().flex_wrap().gap_2().children(items))
}

fn button(id: impl Into<gpui::ElementId>, label: &str, primary: bool) -> gpui::Stateful<gpui::Div> {
    let b = div()
        .id(id)
        .h(px(36.))
        .px_4()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .font_weight(FontWeight::MEDIUM)
        .child(label.to_string());
    if primary {
        b.bg(color(ACTION)).text_color(gpui::white()).hover(|s| s.bg(color(ACTION_HOVER)))
    } else {
        b.border_1().border_color(color(CONTROL_BORDER)).hover(|s| s.bg(color(RAISED)))
    }
}

impl Render for Tracker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.running();
        let s = self.status.clone().unwrap_or_default();
        let got = s.checklist.iter().filter(|n| s.done.get(*n).copied().unwrap_or(false)).count();
        let total = s.checklist.len();
        let complete = running && total > 0 && got == total;
        let log = self.last_log.lock().unwrap().clone();
        let link_note = self.link_note.lock().unwrap().clone();
        #[cfg(windows)]
        let installing = self.installing.load(Ordering::SeqCst);
        #[cfg(not(windows))]
        let installing = false;
        let no_traffic = running
            && self.started_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(60))
            && self.status.as_ref().map_or(true, |status| status.packets == 0);

        let (state, state_color): (String, u32) = if !s.error.is_empty() {
            (format!("Capture failed: {}", s.error), ERROR)
        } else if installing {
            ("Installing Npcap…".into(), SECONDARY)
        } else if !running {
            ("Stopped".into(), MUTED)
        } else if self.status.is_none() {
            ("Connecting…".into(), SECONDARY)
        } else if s.packets == 0 {
            ("Log in to the game".into(), TEXT)
        } else if complete {
            ("Ready to import".into(), LINK)
        } else if s.uid != 0 {
            ("Receiving account data".into(), TEXT)
        } else {
            ("Log in to the game".into(), TEXT)
        };
        let selected_language = self.language_index.map(|index| &self.languages[index]);
        let language = selected_language.unwrap_or(&self.languages[0]);
        let language_button = selected_language.map(|l| format!("Language · {}", l.name)).unwrap_or_else(|| "Language".into());
        let language_query = selected_language.map(|l| format!("&lang={}", l.code)).unwrap_or_default();
        let player_url = format!("{SITE}/player/import/{}?trackerVersion={VERSION}{language_query}", self.session);
        let map_url = format!("{SITE}/map?tracker={}{language_query}", self.session);
        let dash = || "—".to_string();
        let value = |v: String| div().text_color(color(TEXT)).child(v);
        let note = if installing {
            Some((format!("{log} Accept the Windows prompt and click through the Npcap installer; capture starts when it finishes."), SECONDARY))
        } else if !s.error.is_empty() {
            Some((s.error.clone(), ERROR))
        } else if !running && !log.is_empty() {
            Some((log, ERROR))
        } else if running && !link_note.is_empty() {
            Some((link_note, LINK))
        } else if complete {
            Some(("Click Open import to finish on encore.moe. The link is also copied: if no browser opens, paste it into your browser.".into(), LINK))
        } else if no_traffic {
            Some(("No game traffic seen yet. Log in to the game, or log out and back in. If this continues, close VPN apps (Cloudflare WARP etc.) and try again.".into(), ERROR))
        } else {
            None
        };

        let session = panel("Session", None)
            .w(px(320.))
            .flex_none()
            .child(row("Status", div().text_color(color(state_color)).child(state), false))
            .child(row("Player", value(if s.name.is_empty() { dash() } else { s.name.clone() }), false))
            .child(row("UID", value(if s.uid == 0 { dash() } else { s.uid.to_string() }).font_family(MONO), false))
            .child(row("Packets", value(s.packets.to_string()).font_family(MONO), true))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .pt_4()
                    .child(
                        button("toggle", if running { "Stop capture" } else { "Start capture" }, !running && !complete)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.running() { this.stop() } else { this.start() }
                                cx.notify();
                            })),
                    )
                    .children(running.then(|| {
                        let url = map_url.clone();
                        button("live-map", "Live map", false).on_click(cx.listener(move |this, _, _, cx| this.open_link(&url, cx)))
                    }))
                    .children((running && (complete || s.uid != 0)).then(|| {
                        let url = player_url.clone();
                        button("import", "Open import", true).on_click(cx.listener(move |this, _, _, cx| this.open_link(&url, cx)))
                    })),
            )
            .children(note.map(|(text, tint)| div().pt_4().text_xs().text_color(color(tint)).child(text)));

        let bar_width = if total == 0 { 0. } else { got as f32 / total as f32 };
        let extras = s.extras.iter().map(|name| chip(language.label(name), s.done.get(name).copied().unwrap_or(false)));
        let endgame = s.endgame.iter().map(|name| {
            let mode = chip(language.label(name), s.done.get(name).copied().unwrap_or(false));
            if name == "Tower of Adversity" {
                mode.id("tower-clear-times")
                    .cursor_pointer()
                    .hover(|style| style.border_color(color(LINK)))
                    .child(div().text_xs().text_color(color(LINK)).child(if self.tower_expanded { "▴" } else { "▾" }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tower_expanded = !this.tower_expanded;
                        if this.tower_expanded {
                            this.body_scroll.scroll_to_bottom();
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                mode.into_any_element()
            }
        });
        let account = panel("Account data", Some(format!("{got} / {total}")))
            .flex_1()
            .min_w(px(0.))
            .child(
                div()
                    .h(px(4.))
                    .mb_2()
                    .rounded(px(2.))
                    .bg(color(RAISED))
                    .child(div().h_full().rounded(px(2.)).bg(color(PRIMARY)).w(gpui::relative(bar_width))),
            )
            .children(s.checklist.iter().enumerate().map(|(i, n)| {
                row(language.label(n), received(s.done.get(n).copied().unwrap_or(false)), i + 1 == total)
            }))
            .child(chips("Extras", "sent at login", extras))
            .child(chips("Endgame modes", "open each one in game", endgame))
            .children(self.tower_expanded.then(|| tower_times(s.tower_clears.as_ref())));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(PAGE))
            .text_color(color(TEXT))
            .text_sm()
            .font_family(BODY)
            .child(
                div()
                    .h(px(52.))
                    .px_6()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(color(SURFACE))
                    .border_b_1()
                    .border_color(color(BORDER))
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("encore.moe"))
                    .child(div().text_color(color(MUTED)).child(format!("Tracker v{VERSION}")))
                    .child(div().flex_1())
                    .child(button("game-language", &language_button, false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_languages = !this.show_languages;
                            cx.notify();
                        })))
                    .children(self.update_version.as_ref().map(|version| {
                        button("tracker-update", &format!("Update available · v{version}"), false)
                            .on_click(|_, _, _| open_detached(RELEASES.to_string()))
                    }))
                    .child({
                        let url = selected_language.map(|l| format!("{SITE}/?lang={}", l.code)).unwrap_or_else(|| SITE.to_string());
                        div()
                            .id("site")
                            .text_xs()
                            .text_color(color(LINK))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child("encore.moe ↗")
                            .on_click(move |_, _, _| open_detached(url.clone()))
                    }),
            )
            .children(self.show_languages.then(|| {
                let choices = std::iter::once((None, "Website default")).chain(
                    self.languages.iter().enumerate().map(|(index, option)| (Some(index), option.name.as_str())),
                );
                div().flex().flex_wrap().gap_2().px_6().py_2().children(choices.enumerate().map(|(key, (index, name))| {
                    button(("language-option", key), name, index == self.language_index)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.language_index = index;
                            this.show_languages = false;
                            cx.notify();
                        }))
                }))
            }))
            .child(
                div()
                    .id("body")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.body_scroll)
                    .p_8()
                    .child(div().flex().items_start().gap_6().child(session).child(account)),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(980.), px(700.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some(SharedString::from("encore.moe Tracker")), ..Default::default() }),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let session = session_id();
                    let mut t = Tracker {
                        child: None,
                        #[cfg(windows)]
                        want: false,
                        #[cfg(windows)]
                        installing: Arc::default(),
                        status: None,
                        tower_expanded: false,
                        body_scroll: ScrollHandle::new(),
                        update_version: None,
                        started_at: None,
                        last_log: Arc::default(),
            link_note: Arc::default(),
                        session: session.clone(),
                        languages: serde_json::from_str(include_str!("../../assets/game-languages.json")).expect("bundled game languages"),
                        language_index: None,
                        show_languages: false,
                    };
                    t.start();
                    cx.spawn(async move |this, cx| loop {
                        let version = cx.background_executor().spawn(async { fetch_update() }).await;
                        if this.update(cx, |t: &mut Tracker, cx: &mut Context<Tracker>| {
                            t.update_version = version;
                            cx.notify();
                        }).is_err() {
                            break;
                        }
                        cx.background_executor().timer(Duration::from_secs(15 * 60)).await;
                    }).detach();
                    cx.spawn(async move |this, cx| loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let polled = session.clone();
                        let status = cx.background_executor().spawn(async move { fetch_status(&polled) }).await;
                        if this.update(cx, |t: &mut Tracker, cx: &mut Context<Tracker>| {
                            #[cfg(windows)]
                            if t.want && !t.installing.load(Ordering::SeqCst) && npcap_ok() {
                                t.start();
                            }
                            if status.is_some() || !t.running() {
                                t.status = status;
                            }
                            cx.notify();
                        }).is_err() {
                            break;
                        }
                    })
                    .detach();
                    t
                })
            },
        )
        .unwrap();
        cx.activate(true);
    });
}

impl Tracker {
    /// Copy the link, then open it. The result shows under the buttons, since a failed open is otherwise silent.
    fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.to_string()));
        *self.link_note.lock().unwrap() = "Opening your browser… The link is also copied.".into();
        let (url, note) = (url.to_string(), self.link_note.clone());
        std::thread::spawn(move || {
            *note.lock().unwrap() = match open_in_browser(&url) {
                Ok(()) => "Opened in your browser. The link is also copied, if you need to paste it.".into(),
                Err(e) => format!("Could not open your browser ({e}). The link is copied: paste it into your browser."),
            };
        });
        cx.notify();
    }
}

fn open_detached(url: String) {
    std::thread::spawn(move || {
        let _ = open_in_browser(&url);
    });
}

/// GPUI's open_url calls ShellExecuteW on a thread without COM and drops the error; on some PCs that opens nothing.
#[cfg(windows)]
fn open_in_browser(url: &str) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(hwnd: *mut c_void, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (op, file) = (wide("open"), wide(url));
    // COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE, as the ShellExecute docs ask.
    let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), 0x2 | 0x4) };
    let ret = unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    let shell_error = std::io::Error::last_os_error();
    if hr >= 0 {
        unsafe { CoUninitialize() };
    }
    if ret > 32 {
        return Ok(());
    }
    match hidden(Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url])).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("ShellExecute {ret}: {shell_error}; rundll32 exit {status}")),
        Err(e) => Err(format!("ShellExecute {ret}: {shell_error}; rundll32: {e}")),
    }
}

#[cfg(not(windows))]
fn open_in_browser(url: &str) -> Result<(), String> {
    match Command::new("xdg-open").arg(url).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("xdg-open exit {status}")),
        Err(e) => Err(e.to_string()),
    }
}
