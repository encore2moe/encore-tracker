use super::{
    compass::{Target, visible, wrap},
    live::{Requests, Update},
};
use crate::{BODY, LINK, MONO, PAGE, PRIMARY, SECONDARY, TEXT, Tracker, color};
use gpui::{
    Context, FontWeight, Image, IntoElement, Render, Window, WindowBackgroundAppearance, WindowKind, WindowOptions, div, img,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, CloseHandle, HWND, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::PWSTR,
};

const HEIGHT: f32 = 88.;
const TURN: f32 = 0.14;

pub fn enable_dpi_scaling() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn game_area(demo: bool) -> Option<RECT> {
    unsafe {
        if demo {
            return Some(RECT { right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN), ..Default::default() });
        }
        // Only the foreground top-level window can qualify.
        let hwnd = GetForegroundWindow();
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        let image = String::from_utf16_lossy(&path[..len as usize]);
        if !image.rsplit('\\').next()?.eq_ignore_ascii_case("Client-Win64-Shipping.exe") {
            return None;
        }
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        GetClientRect(hwnd, &mut rect).ok()?;
        ClientToScreen(hwnd, &mut origin).ok().ok()?;
        rect.left = origin.x;
        rect.top = origin.y;
        rect.right += origin.x;
        rect.bottom += origin.y;
        (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
    }
}

fn prepare(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let frame = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MAXIMIZEBOX | WS_MINIMIZEBOX;
        SetWindowLongPtrW(hwnd, GWL_STYLE, ((style & !frame.0) | WS_POPUP.0) as isize);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let flags = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | flags.0) as isize);
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)
    }
}

fn place(hwnd: HWND, rect: RECT) -> windows::core::Result<()> {
    let width = rect.right - rect.left;
    let scale = (rect.bottom - rect.top) as f32 / 1080.;
    let w = (width as f32 * 0.45).round() as i32;
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            rect.left + (width - w) / 2,
            rect.top + (24. * scale).round() as i32,
            w,
            (HEIGHT * scale).round() as i32,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        )
    }
}

pub fn run(requests: Arc<Requests>, updates: Receiver<Update>, demo: bool, cx: &mut Context<Tracker>) {
    cx.spawn(async move |tracker, cx| {
        let mut hwnd = HWND::default();
        let Ok(view) = cx.open_window(
            WindowOptions {
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                show: false,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            |window, cx| {
                let RawWindowHandle::Win32(raw) = window.window_handle().unwrap().as_raw() else { unreachable!() };
                hwnd = HWND(raw.hwnd.get() as *mut _);
                cx.new(|_| Strip {
                    requests: requests.clone(),
                    icons: HashMap::new(),
                    targets: vec![],
                    from: 0.,
                    yaw: 0.,
                    drawn: 0.,
                    start: Instant::now(),
                })
            },
        ) else {
            return;
        };
        let mut area = None;
        let mut check = Instant::now();
        let mut frame = None;
        let mut ready = false;
        // WM_SIZE can re-enter GPUI. All native window changes happen outside App borrows.
        if prepare(hwnd).is_ok() {
            while !requests.stopped() {
                for update in updates.try_iter() {
                    match update {
                        Update::Waiting(note) => {
                            ready = false;
                            frame = None;
                            let _ = tracker.update(cx, |t, cx| {
                                t.tweak.groups.clear();
                                t.tweak.note = note;
                                cx.notify();
                            });
                        }
                        Update::Groups(groups) => {
                            let _ = tracker.update(cx, |t, cx| {
                                let tweak = &mut t.tweak;
                                if tweak.groups != groups {
                                    if tweak.settings.add_defaults(&groups) {
                                        tweak.save();
                                    }
                                    tweak.groups = groups;
                                    cx.notify();
                                }
                            });
                        }
                        Update::Frame(yaw, targets) => {
                            ready = true;
                            frame = Some((yaw, targets));
                        }
                    }
                }
                let was_visible = area.is_some();
                if !ready || Instant::now() >= check {
                    if !demo
                        && !tracker
                            .update(cx, |t, cx| {
                                if t.running() {
                                    return true;
                                }
                                t.tweak.stop();
                                cx.notify();
                                false
                            })
                            .unwrap_or(false)
                    {
                        break;
                    }
                    let next = if ready { game_area(demo) } else { None };
                    if next != area {
                        if let Some(rect) = next {
                            if place(hwnd, rect).is_err() {
                                break;
                            }
                        } else {
                            unsafe {
                                let _ = ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                        area = next;
                    }
                    check = Instant::now() + Duration::from_millis(250);
                }
                if area.is_some() && view.update(cx, |strip, _, cx| strip.tick(frame.take(), was_visible, cx)).is_err() {
                    break;
                }
                let interval = if area.is_some() { 32 } else { 250 };
                cx.background_executor().timer(Duration::from_millis(interval)).await;
            }
        }
        let _ = view.update(cx, |_, window, _| window.remove_window());
    })
    .detach();
}

struct Strip {
    requests: Arc<Requests>,
    icons: HashMap<String, Option<Arc<Image>>>,
    targets: Vec<Target>,
    from: f32,
    yaw: f32,
    drawn: f32,
    start: Instant,
}

impl Strip {
    fn heading(&self) -> f32 {
        let t = self.start.elapsed().as_secs_f32() / TURN;
        if t >= 1. { self.yaw } else { self.from + wrap(self.yaw - self.from) * t }
    }

    fn tick(&mut self, frame: Option<(f32, Vec<Target>)>, animate: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        if let Some((yaw, targets)) = frame {
            changed = self.yaw != yaw || self.targets != targets;
            if self.yaw != yaw {
                self.from = if animate { self.heading() } else { yaw };
                self.start = Instant::now();
                self.yaw = yaw;
            }
            self.targets = targets;
        }
        // The last tick of a turn still needs to draw the exact target.
        if changed || self.drawn != self.heading() {
            cx.notify();
        }
    }

    fn icon(&mut self, name: String, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        if let Some(image) = self.icons.get(&name) {
            return image.clone();
        }
        self.icons.insert(name.clone(), None);
        let requests = self.requests.clone();
        cx.spawn(async move |strip, cx| {
            let result = cx.background_executor().spawn(async move { (requests.icon(&name), name) }).await;
            if let (Some(image), name) = result {
                let _ = strip.update(cx, |strip, cx| {
                    strip.icons.insert(name, Some(image));
                    cx.notify();
                });
            }
        })
        .detach();
        None
    }
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let yaw = self.heading();
        self.drawn = yaw;
        let viewport = window.viewport_size();
        let dpi = window.scale_factor();
        let scale = f32::from(viewport.height) * dpi / HEIGHT;
        let dp = |n: f32| px((n * scale).round() / dpi);
        let width = f32::from(viewport.width) * dpi / scale;
        let half = width / 2.;
        let span = width - 64.;
        let dark = color(PAGE).opacity(0.82);
        let fade = |angle| linear_gradient(angle, linear_color_stop(dark.opacity(0.), 0.), linear_color_stop(dark, 1.));
        let mut strip = div().size_full().overflow_hidden().font_family(BODY).text_color(color(TEXT)).child(
            div()
                .absolute()
                .size_full()
                .flex()
                .child(div().h_full().w(dp(44.)).bg(fade(90.)))
                .child(div().flex_1().h_full().bg(dark))
                .child(div().h_full().w(dp(44.)).bg(fade(270.))),
        );
        for i in 0..72 {
            let angle = wrap(i as f32 * 5. - yaw);
            if angle.abs() > 60. {
                continue;
            }
            let center = half + angle * span / 120.;
            if i % 18 == 0 {
                strip = strip.child(
                    div()
                        .absolute()
                        .left(dp(center - 12.))
                        .top(dp(1.))
                        .w(dp(24.))
                        .text_center()
                        .font_weight(FontWeight::BOLD)
                        .text_size(dp(16.))
                        .line_height(dp(21.))
                        .child(["E", "S", "W", "N"][i / 18]),
                );
            } else {
                let h = if i % 3 == 0 { 10. } else { 5. };
                strip = strip.child(
                    div().absolute().left(dp(center)).top(dp(19. - h)).w(dp(1.).max(px(1. / dpi))).h(dp(h)).bg(color(SECONDARY)),
                );
            }
        }
        strip =
            strip.child(div().absolute().left(dp(32.)).right(dp(32.)).top(dp(23.)).h(dp(1.)).bg(color(SECONDARY).opacity(0.4))).child(
                div()
                    .absolute()
                    .left(dp(half - 10.))
                    .top(dp(16.))
                    .w(dp(20.))
                    .text_center()
                    .text_size(dp(17.))
                    .line_height(dp(17.))
                    .text_color(color(LINK))
                    .child("▼"),
            );
        for (index, x, label) in visible(&self.targets, yaw, span) {
            let center = x + 32.;
            let image = self.icon(self.targets[index].icon.clone(), cx);
            let icon = match image.and_then(|image| image.use_render_image(window, cx)) {
                Some(image) => img(image).size(dp(36.)).into_any_element(),
                None => div().size(dp(11.)).rounded_full().bg(color(PRIMARY)).border_1().border_color(color(TEXT)).into_any_element(),
            };
            strip = strip.child(
                div()
                    .absolute()
                    .top(dp(28.))
                    .left(dp(center - 30.))
                    .w(dp(60.))
                    .h(dp(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            );
            if label {
                let t = &self.targets[index];
                let arrow = if t.dz > 10. {
                    "↑"
                } else if t.dz < -10. {
                    "↓"
                } else {
                    ""
                };
                strip = strip.child(
                    div()
                        .absolute()
                        .top(dp(62.))
                        .left(dp(center - 30.))
                        .w(dp(60.))
                        .font_family(MONO)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(dp(14.))
                        .line_height(dp(19.))
                        .text_center()
                        .child(format!("{:.0}m{arrow}", t.distance)),
                );
            }
        }
        strip
    }
}
