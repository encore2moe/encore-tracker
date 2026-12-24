mod compass;
mod live;
mod overlay;

use crate::{BORDER, CONTROL_BORDER, LINK, MONO, MUTED, PRIMARY, RAISED, TEXT, Tracker, button, color, panel, row};
use compass::{Entry, Group, Settings};
use gpui::{Context, Div, div, prelude::*, px};
use live::Live;
pub use overlay::enable_dpi_scaling;
use std::{collections::HashSet, fs, path::PathBuf};

fn directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("encore-tracker"))
}

const WAITING: &str = "Waiting for a live position.";

pub struct Tweak {
    pub demo: bool,
    settings: Settings,
    live: Option<Live>,
    note: &'static str,
    groups: Vec<Group>,
    expanded: HashSet<String>,
}

impl Tweak {
    pub fn new() -> Self {
        #[cfg(debug_assertions)]
        let demo = std::env::var_os("ENCORE_TWEAK_DEMO").is_some();
        #[cfg(not(debug_assertions))]
        let demo = false;
        let settings = if demo {
            Settings { compass: true, ..Default::default() }
        } else {
            directory()
                .and_then(|dir| fs::read(dir.join("tweak.json")).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        };
        Self { demo, settings, live: None, note: WAITING, groups: vec![], expanded: HashSet::new() }
    }

    fn save(&self) {
        if !self.demo
            && let Some(dir) = directory()
        {
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join("tweak.json"), serde_json::to_vec(&self.settings).unwrap());
        }
    }

    pub fn stop(&mut self) {
        self.live = None;
        self.groups.clear();
        self.note = WAITING;
    }

    pub fn panel(&mut self, running: bool, session: &str, language: &str, cx: &mut Context<Tracker>) -> Div {
        let on = self.settings.compass;
        if !on || !(running || self.demo) {
            self.stop();
        } else if let Some(live) = &mut self.live {
            if live.language != language {
                live.configure(language.into(), &self.settings);
            }
        } else {
            let (live, updates) = Live::start(session.into(), language.into(), self.settings.clone(), self.demo);
            overlay::run(live.requests.clone(), updates, self.demo, cx);
            self.live = Some(live);
        }

        let mut view = panel("Tweak", None).w(px(320.)).flex_none().child(row(
            "Compass",
            button("compass", if on { "On" } else { "Off" }, on).on_click(cx.listener(|tracker, _, _, cx| {
                let tweak = &mut tracker.tweak;
                tweak.settings.compass = !tweak.settings.compass;
                if !tweak.settings.compass {
                    tweak.stop();
                }
                tweak.save();
                cx.notify();
            })),
            true,
        ));
        if self.groups.is_empty() {
            return view.child(div().text_xs().text_color(color(MUTED)).child(if on {
                self.note
            } else {
                "Filters appear with a live position."
            }));
        }
        for g in &self.groups {
            let expanded = self.expanded.contains(&g.id);
            let key = g.id.clone();
            view = view.child(
                div().flex().gap_1().mt_2().items_center().child(self.filter(g, None, cx)).child(
                    div()
                        .id(gpui::SharedString::from(format!("expand-{key}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(30.))
                        .rounded(px(4.))
                        .text_color(color(MUTED))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(RAISED)).text_color(color(LINK)))
                        .child(if expanded { "▴" } else { "▾" })
                        .on_click(cx.listener(move |tracker, _, _, cx| {
                            let open = &mut tracker.tweak.expanded;
                            if !open.remove(&key) {
                                open.insert(key.clone());
                            }
                            cx.notify();
                        })),
                ),
            );
            if expanded {
                for e in &g.entries {
                    view = view.child(div().pl_3().mt_1().flex().child(self.filter(g, Some(e), cx)));
                }
            }
        }
        view
    }

    fn filter(&self, group: &Group, entry: Option<&Entry>, cx: &mut Context<Tracker>) -> gpui::Stateful<Div> {
        let group_id = group.id.clone();
        let (name, ids, count) = match entry {
            Some(e) => (&e.name, e.ids.clone(), e.count),
            None => (
                &group.name,
                group.entries.iter().flat_map(|e| e.ids.iter().cloned()).collect(),
                group.entries.iter().map(|e| e.count).sum(),
            ),
        };
        let active = ids.iter().filter(|id| self.settings.categories.contains(*id)).count();
        let mark = if active == 0 {
            "○"
        } else if active == ids.len() {
            "✓"
        } else {
            "−"
        };
        let tint = if active == 0 { MUTED } else { LINK };
        div()
            .id(gpui::SharedString::from(if entry.is_none() { format!("group-{group_id}") } else { ids[0].clone() }))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(4.))
            .when(entry.is_none(), |s| s.bg(color(RAISED)).border_1().border_color(color(if active > 0 { PRIMARY } else { BORDER })))
            .cursor_pointer()
            .hover(|s| s.bg(color(BORDER)).border_color(color(CONTROL_BORDER)))
            .child(div().text_color(color(tint)).child(mark))
            .child(div().flex_1().min_w_0().text_color(color(if active > 0 { TEXT } else { MUTED })).child(name.to_string()))
            .child(div().font_family(MONO).text_xs().text_color(color(tint)).child(count.to_string()))
            .on_click(cx.listener(move |tracker, _, _, cx| {
                let tweak = &mut tracker.tweak;
                tweak.settings.toggle(&group_id, &ids);
                if let Some(live) = &mut tweak.live {
                    live.configure(live.language.clone(), &tweak.settings);
                }
                tweak.save();
                cx.notify();
            }))
    }
}
