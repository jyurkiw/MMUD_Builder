//! The builder project: the area files the editor writes (`areas/*.toml`, silvermere-world's
//! builder format), and the edits made to them.
//!
//! The project's rooms have names, not numbers; numbers come from compiling. On the map they
//! go by a key of their own, numbered from [`OURS`] (never a real room number), which lasts
//! while the editor runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use silvermere_world::compile::{direction, parse_key};
use silvermere_world::model::{Area, AreaHead, Claims, ExitLine, Room};

use crate::data::Key;

/// The first map key of a project room: far above any room number.
pub const OURS: u32 = 2_000_000_000;

pub fn is_ours(k: Key) -> bool {
    k.room >= OURS
}

/// One area file.
pub struct AreaFile {
    pub path: PathBuf,
    pub area: Area,
    /// Changed since it was saved.
    pub dirty: bool,
}

pub struct Project {
    pub dir: PathBuf,
    pub areas: Vec<AreaFile>,
    /// Room name to its map key.
    keys: HashMap<String, Key>,
    next: u32,
}

/// Where a project room is: area and index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub area: usize,
    pub room: usize,
}

impl Project {
    /// Reads every area file in `dir/areas`.
    pub fn load(dir: &Path) -> Result<Project, String> {
        let mut p = Project {
            dir: dir.to_path_buf(),
            areas: Vec::new(),
            keys: HashMap::new(),
            next: OURS,
        };
        let areas = dir.join("areas");
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&areas) {
            Ok(entries) => entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "toml"))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("{}: {e}", areas.display())),
        };
        files.sort();
        for path in files {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let area = Area::from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            p.areas.push(AreaFile {
                path,
                area,
                dirty: false,
            });
        }
        p.reindex();
        Ok(p)
    }

    /// Gives every room a key, keeping the ones it has.
    fn reindex(&mut self) {
        let mut keys = HashMap::new();
        for a in &self.areas {
            for r in &a.area.room {
                let k = match self.keys.get(&r.name) {
                    Some(k) if k.map == a.area.area.map => *k,
                    _ => {
                        self.next += 1;
                        Key {
                            map: a.area.area.map,
                            room: self.next,
                        }
                    }
                };
                keys.insert(r.name.clone(), k);
            }
        }
        self.keys = keys;
    }

    pub fn dirty(&self) -> bool {
        self.areas.iter().any(|a| a.dirty)
    }

    /// Writes every changed area file.
    pub fn save(&mut self) -> Result<(), String> {
        for a in self.areas.iter_mut().filter(|a| a.dirty) {
            if let Some(dir) = a.path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            let text = a.area.to_toml().map_err(|e| e.to_string())?;
            std::fs::write(&a.path, text).map_err(|e| format!("{}: {e}", a.path.display()))?;
            a.dirty = false;
        }
        Ok(())
    }

    pub fn areas(&self) -> impl Iterator<Item = &Area> {
        self.areas.iter().map(|a| &a.area)
    }

    pub fn key(&self, name: &str) -> Option<Key> {
        self.keys.get(name).copied()
    }

    pub fn find(&self, k: Key) -> Option<At> {
        for (ai, a) in self.areas.iter().enumerate() {
            if a.area.area.map != k.map {
                continue;
            }
            for (ri, r) in a.area.room.iter().enumerate() {
                if self.keys.get(&r.name) == Some(&k) {
                    return Some(At { area: ai, room: ri });
                }
            }
        }
        None
    }

    pub fn room(&self, k: Key) -> Option<&Room> {
        let at = self.find(k)?;
        Some(&self.areas[at.area].area.room[at.room])
    }

    /// The room at `k`, to change; its area is marked changed.
    pub fn room_mut(&mut self, k: Key) -> Option<&mut Room> {
        let at = self.find(k)?;
        let a = &mut self.areas[at.area];
        a.dirty = true;
        Some(&mut a.area.room[at.room])
    }

    /// How an exit names room `k`: a project room by name, a stock room by number.
    pub fn end_name(&self, k: Key) -> String {
        match self.room(k) {
            Some(r) => r.name.clone(),
            None => k.to_string(),
        }
    }

    /// The room an exit end names, on `map`.
    pub fn end_key(&self, s: &str, map: u32) -> Option<Key> {
        if s.contains('/') {
            parse_key(s).map(|(m, r)| Key { map: m, room: r })
        } else {
            self.key(s).filter(|k| k.map == map)
        }
    }

    /// Every exit line, with its area.
    pub fn exits(&self) -> impl Iterator<Item = (usize, usize, &ExitLine)> {
        self.areas
            .iter()
            .enumerate()
            .flat_map(|(ai, a)| a.area.exit.iter().enumerate().map(move |(i, x)| (ai, i, x)))
    }

    /// The area new rooms on `map` go in: the one `near` is in, else the map's first, else a
    /// new `areas/map-<n>.toml`.
    fn area_for(&mut self, map: u32, near: Option<Key>) -> usize {
        if let Some(at) = near.and_then(|k| self.find(k)) {
            return at.area;
        }
        if let Some(i) = self.areas.iter().position(|a| a.area.area.map == map) {
            return i;
        }
        self.areas.push(AreaFile {
            path: self.dir.join("areas").join(format!("map-{map}.toml")),
            area: Area {
                area: AreaHead {
                    name: format!("Map {map}"),
                    map,
                },
                ..Default::default()
            },
            dirty: true,
        });
        self.areas.len() - 1
    }

    /// A name no room has: `room-1`, `room-2`, ...
    pub fn free_name(&self, stem: &str) -> String {
        (1..)
            .map(|n| format!("{stem}-{n}"))
            .find(|n| !self.keys.contains_key(n))
            .expect("a free name")
    }

    /// A new room `dir` of `from`, at `at`, joined to it both ways. `like` is the stock room
    /// it copies. Returns its key.
    pub fn dig(&mut self, from: Key, dir: &str, at: [i32; 3], like: Key, title: &str) -> Key {
        let map = from.map;
        let ai = self.area_for(map, Some(from));
        let name = self.free_name("room");
        let from_name = self.end_name(from);
        let a = &mut self.areas[ai];
        a.area.room.push(Room {
            name: name.clone(),
            like: like.to_string(),
            at,
            title: title.to_string(),
            ..Default::default()
        });
        a.area.exit.push(ExitLine {
            from: from_name,
            dir: dir.to_string(),
            to: name.clone(),
            one_way: false,
        });
        a.dirty = true;
        self.reindex();
        self.key(&name).expect("just added")
    }

    /// Renames a room, and every exit that names it. Refused if the name is taken or bad.
    pub fn rename(&mut self, k: Key, to: &str) -> Result<(), String> {
        let to = to.trim();
        if to.is_empty() || to.contains('/') {
            return Err("a name can't be empty or hold a `/`".into());
        }
        if self.keys.contains_key(to) {
            return Err(format!("a room is already named `{to}`"));
        }
        let Some(old) = self.room(k).map(|r| r.name.clone()) else {
            return Err("no such room".into());
        };
        for a in &mut self.areas {
            for r in &mut a.area.room {
                if r.name == old {
                    r.name = to.to_string();
                    a.dirty = true;
                }
            }
            for x in &mut a.area.exit {
                for end in [&mut x.from, &mut x.to] {
                    if *end == old {
                        *end = to.to_string();
                        a.dirty = true;
                    }
                }
            }
        }
        if let Some(key) = self.keys.remove(&old) {
            self.keys.insert(to.to_string(), key);
        }
        Ok(())
    }

    /// Deletes a room and every exit to or from it.
    pub fn delete(&mut self, k: Key) {
        let Some(at) = self.find(k) else { return };
        let name = self.areas[at.area].area.room.remove(at.room).name;
        for a in &mut self.areas {
            let before = a.area.exit.len();
            a.area.exit.retain(|x| x.from != name && x.to != name);
            a.dirty |= before != a.area.exit.len();
        }
        self.areas[at.area].dirty = true;
        self.reindex();
    }

    /// Adds an exit from `from` to `to`, in the area of whichever is a project room.
    pub fn add_exit(&mut self, from: Key, dir: &str, to: Key, one_way: bool) -> Result<(), String> {
        if direction(dir).is_none() {
            return Err(format!("no direction `{dir}`"));
        }
        if from.map != to.map {
            return Err("an exit can't leave its map".into());
        }
        let home = if is_ours(from) { from } else { to };
        if !is_ours(home) {
            return Err("one end must be one of the editor's rooms".into());
        }
        let ai = self.area_for(from.map, Some(home));
        let x = ExitLine {
            from: self.end_name(from),
            dir: dir.to_string(),
            to: self.end_name(to),
            one_way,
        };
        let a = &mut self.areas[ai];
        a.area.exit.push(x);
        a.dirty = true;
        Ok(())
    }

    pub fn exit_mut(&mut self, area: usize, i: usize) -> Option<&mut ExitLine> {
        let a = self.areas.get_mut(area)?;
        a.dirty = true;
        a.area.exit.get_mut(i)
    }

    pub fn remove_exit(&mut self, area: usize, i: usize) {
        if let Some(a) = self.areas.get_mut(area)
            && i < a.area.exit.len()
        {
            a.area.exit.remove(i);
            a.dirty = true;
        }
    }

    /// The last compile's claims (`build/builder.claims.toml`), or none.
    pub fn claims(&self) -> Claims {
        read_claims(&self.build_dir().join("builder.claims.toml")).unwrap_or_default()
    }

    pub fn build_dir(&self) -> PathBuf {
        self.dir.join("build")
    }
}

pub fn read_claims(path: &Path) -> Option<Claims> {
    let text = std::fs::read_to_string(path).ok()?;
    Claims::from_toml(&text).ok()
}
