use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Settings {
    pub compass: bool,
    pub categories: BTreeSet<String>,
    // Remember opt-outs separately so a chest tier first seen on another map defaults on.
    #[serde(default)]
    pub(super) disabled_defaults: BTreeSet<String>,
}

fn default_on(group: &str, id: &str) -> bool {
    group == "explore/1" || matches!(id, "mark/SP_IconMap_Play_15_UI" | "mark/SP_IconMap_Play_119_UI")
}

impl Settings {
    fn selected(&self, group: &str, id: &str) -> bool {
        self.categories.contains(id) || default_on(group, id) && !self.disabled_defaults.contains(id)
    }

    pub fn add_defaults(&mut self, groups: &[Group]) -> bool {
        let before = self.categories.len();
        for g in groups {
            for id in g.entries.iter().flat_map(|e| &e.ids) {
                if default_on(&g.id, id) && !self.disabled_defaults.contains(id) {
                    self.categories.insert(id.clone());
                }
            }
        }
        self.categories.len() != before
    }

    pub fn toggle(&mut self, group: &str, ids: &[String]) {
        let on = !ids.iter().all(|id| self.categories.contains(id));
        for id in ids {
            if on {
                self.disabled_defaults.remove(id);
                self.categories.insert(id.clone());
            } else {
                self.categories.remove(id);
                if default_on(group, id) {
                    self.disabled_defaults.insert(id.clone());
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Category {
    id: String,
    group_id: String,
    group: String,
    name: String,
    icon: String,
}

// The map API serializes this struct as a sequence, with an optional sixth column.
#[derive(Deserialize)]
struct Marker {
    category: usize,
    x: f32,
    y: f32,
    z: f32,
    entity: i64,
    #[serde(default)]
    _title: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
pub struct Map {
    categories: Vec<Category>,
    markers: Vec<Marker>,
    #[serde(default)]
    areas: HashMap<String, Vec<i64>>,
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Scan {
    map_found: Vec<String>,
    map_seen: Vec<String>,
    map_trail: HashMap<String, Vec<String>>,
    explore: Vec<Area>,
}

#[derive(Deserialize, PartialEq)]
struct Area {
    #[serde(default, rename = "exploreProgress")]
    progress: Vec<Progress>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Progress {
    explore_progress_id: u32,
    #[serde(default)]
    cur_count: usize,
    #[serde(default)]
    total_count: usize,
}

#[derive(Default, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub ids: Vec<String>,
    pub count: usize,
}

impl Map {
    // Relay scans are cumulative snapshots. Seen cancels inference, never an explicit find or a completed area.
    fn found(&self, map_id: u32, scan: &Scan) -> HashSet<i64> {
        let prefix = format!("{map_id}_");
        let ids = |keys: &[String]| keys.iter().filter_map(|k| k.strip_prefix(&prefix)?.parse::<i64>().ok()).collect::<HashSet<_>>();
        let mut found = ids(&scan.map_found);
        for p in scan.explore.iter().flat_map(|area| &area.progress) {
            if p.total_count > 0
                && p.cur_count >= p.total_count
                && let Some(area) = self.areas.get(&p.explore_progress_id.to_string())
                && area.len() == p.total_count
            {
                found.extend(area);
            }
        }
        let Some(trail) = scan.map_trail.get(&map_id.to_string()).filter(|t| !t.is_empty()) else { return found };
        let seen = ids(&scan.map_seen);
        let mut columns: HashMap<i32, Vec<i32>> = HashMap::new();
        for (x, y) in trail.iter().filter_map(|s| {
            let (x, y) = s.split_once('_')?;
            Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
        }) {
            columns.entry(x).or_default().push(y);
        }
        let infer: Vec<_> = self
            .categories
            .iter()
            .map(|c| {
                let name = format!("{} {}", c.group, c.name).to_ascii_lowercase();
                ["chest", "casket", "heritage", "rafter kite", "supply pack"].iter().any(|s| name.contains(s))
            })
            .collect();
        for m in &self.markers {
            if infer.get(m.category) != Some(&true) || seen.contains(&m.entity) || found.contains(&m.entity) {
                continue;
            }
            let x = (m.x / 10.).floor() as i32;
            let y = (m.y / 10.).floor() as i32;
            // Same 100 m circle of ten-metre cells as applyWorldScan, including negative coordinates.
            if (-10..=10).any(|dx| {
                columns.get(&x.saturating_add(dx)).is_some_and(|ys| {
                    ys.iter().any(|cy| {
                        let dy = y.abs_diff(*cy);
                        dy <= 10 && dx * dx + (dy * dy) as i32 <= 100
                    })
                })
            }) {
                found.insert(m.entity);
            }
        }
        found
    }

    pub fn filters(&self, map_id: u32, scan: &Scan, settings: &Settings) -> (Vec<Group>, Vec<usize>) {
        let found = self.found(map_id, scan);
        let mut counts = vec![0; self.categories.len()];
        let selected: Vec<_> = self.categories.iter().map(|c| settings.selected(&c.group_id, &c.id)).collect();
        let mut remaining = Vec::new();
        for (index, m) in self.markers.iter().enumerate() {
            if m.category >= counts.len() || found.contains(&m.entity) {
                continue;
            }
            counts[m.category] += 1;
            if selected[m.category] {
                remaining.push(index);
            }
        }
        let mut groups = Vec::<Group>::new();
        for (c, count) in self.categories.iter().zip(counts) {
            let group = match groups.iter_mut().find(|g| g.id == c.group_id) {
                Some(g) => g,
                None => groups.push_mut(Group { id: c.group_id.clone(), name: c.group.clone(), entries: vec![] }),
            };
            let entry = match group.entries.iter_mut().find(|e| e.name == c.name) {
                Some(e) => e,
                None => group.entries.push_mut(Entry { name: c.name.clone(), ..Default::default() }),
            };
            entry.ids.push(c.id.clone());
            entry.count += count;
        }
        (groups, remaining)
    }

    pub fn nearby(&self, remaining: &[usize], p: &Position) -> Vec<Target> {
        let (x, y, z) = (p.x / 100., p.y / 100., p.z / 100.);
        let mut targets = Vec::new();
        for &i in remaining {
            let m = &self.markers[i];
            let (dx, dy, dz) = (m.x - x, m.y - y, m.z - z);
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            if distance <= 500. {
                targets.push(Target { distance, bearing: bearing(dx, dy), dz, icon: self.categories[m.category].icon.clone() });
            }
        }
        targets.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        targets
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub map_id: u32,
    #[serde(default)]
    pub instance_id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
}

impl Position {
    pub fn map(&self) -> u32 {
        if self.map_id == 0 { self.instance_id } else { self.map_id }
    }
}

#[derive(PartialEq)]
pub struct Target {
    pub distance: f32,
    pub bearing: f32,
    pub dz: f32,
    pub icon: String,
}

fn bearing(dx: f32, dy: f32) -> f32 {
    dy.atan2(dx).to_degrees()
}

pub fn wrap(degrees: f32) -> f32 {
    (degrees + 180.).rem_euclid(360.) - 180.
}

// Reserve labels nearest first, then paint back to front.
pub fn visible(targets: &[Target], yaw: f32, width: f32) -> Vec<(usize, f32, bool)> {
    let mut labels: Vec<f32> = vec![];
    let mut markers = vec![];
    for (i, target) in targets.iter().enumerate() {
        let angle = wrap(target.bearing - yaw);
        if angle.abs() > 60. {
            continue;
        }
        let x = width * (0.5 + angle / 120.);
        let label = labels.iter().all(|other| (other - x).abs() >= 54.);
        if label {
            labels.push(x);
        }
        markers.push((i, x, label));
        if markers.len() == 20 {
            break;
        }
    }
    markers.reverse();
    markers
}

// Use one flat directory. '!' is outside the accepted alphabet and cannot be a path separator.
pub fn icon_file(icon: &str) -> Option<String> {
    for part in icon.split('/') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return None;
        }
    }
    Some(format!("icon-{}.webp", icon.replace('/', "!")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinal_bearings_and_shortest_turn() {
        assert_eq!([bearing(0., -1.), bearing(1., 0.), bearing(0., 1.), bearing(-1., 0.)], [-90., 0., 90., 180.]);
        assert_eq!([wrap(-179. - 179.), wrap(179. - -179.), wrap(180.), wrap(-180.)], [2., -2., -180., -180.]);
    }

    #[test]
    fn distance_uses_world_cm_and_height() {
        let map: Map = serde_json::from_str(
            r#"{
            "categories":[{"id":"a","groupId":"explore/1","group":"Chest","name":"A","icon":"a"}],
            "markers":[[0,301,402,3,1],[0,4,6,15,2,"with title"],[0,301,402,4,3]]
        }"#,
        )
        .unwrap();
        let p: Position = serde_json::from_str(r#"{"mapId":0,"instanceId":8,"x":100,"y":200,"z":300,"yaw":0}"#).unwrap();
        assert_eq!(p.map(), 8);
        let targets = map.nearby(&[0, 1, 2], &p);
        assert_eq!(targets.len(), 2);
        assert_eq!((targets[0].distance, targets[0].dz, targets[1].distance), (13., 12., 500.));
    }

    #[test]
    fn nearest_visible_twenty_and_one_label_per_collision() {
        let targets: Vec<_> = (0..24)
            .map(|n| Target { distance: n as f32, bearing: if n == 0 { 0. } else { -179. }, dz: 0., icon: String::new() })
            .collect();
        let markers = visible(&targets, 179., 600.);
        assert_eq!(markers.len(), 20);
        assert_eq!(markers[0], (20, 310., false));
        assert_eq!(markers[19], (1, 310., true));
        assert_eq!(markers.iter().filter(|m| m.2).count(), 1);
    }

    #[test]
    fn found_opened_area_and_unseen_trail_cells() {
        let map: Map = serde_json::from_str(
            r#"{
            "categories":[{"id":"a","groupId":"explore/1","group":"Supply Chest","name":"A","icon":""},
                          {"id":"b","groupId":"mark","group":"Legend","name":"Spot","icon":""}],
            "markers":[[0,-1,0,0,1],[0,0,0,0,2],[0,-10,10,0,3],[0,-10,0,0,4],[1,-10,0,0,5]],
            "areas":{"2":[6,7],"3":[8,9],"4":[10]}
        }"#,
        )
        .unwrap();
        let scan: Scan = serde_json::from_str(
            r#"{
            "mapFound":["8_11","9_2"], "mapSeen":["8_11","8_4","8_6"], "mapTrail":{"8":["-11_0"]},
            "explore":[{"exploreProgress":[{"exploreProgressId":2,"curCount":3,"totalCount":2},
                {"exploreProgressId":3,"curCount":1,"totalCount":1},{"exploreProgressId":4,"totalCount":1}]}]
        }"#,
        )
        .unwrap();
        assert_eq!(map.found(8, &scan), HashSet::from([1, 6, 7, 11]));
        let (groups, remaining) = map.filters(8, &scan, &Settings::default());
        assert_eq!(groups[0].entries[0].count, 3);
        assert_eq!(remaining, [1, 2, 3]);
    }

    #[test]
    fn merge_only_within_group_and_save_selected_ids() {
        let map: Map = serde_json::from_str(
            r#"{
            "categories":[{"id":"mark/SP_IconMap_Play_15_UI","groupId":"mark","group":"Legend","name":"Treasure Spot","icon":"a"},
                          {"id":"mark/SP_IconMap_Play_119_UI","groupId":"mark","group":"Legend","name":"Treasure Spot","icon":"b"},
                          {"id":"other","groupId":"other","group":"Other","name":"Treasure Spot","icon":"c"}],
            "markers":[[0,0,0,0,1],[1,0,0,0,2],[2,0,0,0,3]]
        }"#,
        )
        .unwrap();
        let mut settings = Settings::default();
        assert!(!settings.compass);
        let (groups, remaining) = map.filters(8, &Scan::default(), &settings);
        assert_eq!(remaining, [0, 1]);
        assert_eq!((groups.len(), groups[0].entries.len()), (2, 1));
        let spot = &groups[0].entries[0];
        assert_eq!((spot.ids.len(), spot.count), (2, 2));
        settings.add_defaults(&groups);
        settings.toggle("mark", &spot.ids);
        settings.compass = true;
        let restored: Settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(restored.compass);
        assert!(map.filters(8, &Scan::default(), &restored).1.is_empty());
    }

    #[test]
    fn reject_icon_paths() {
        for bad in ["", "/root", "../x", "a/../x", "a//x", r"a\..\x", "C:/x", "x:data", "%2e%2e/x", "a?b", "a.webp"] {
            assert!(icon_file(bad).is_none(), "{bad}");
        }
        assert_eq!(icon_file("UIResources/WorldMapIcon/SP_01-UI").unwrap(), "icon-UIResources!WorldMapIcon!SP_01-UI.webp");
    }
}
