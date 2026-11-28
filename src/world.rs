//! What the map shows: the stock world from the database, with the project's rooms and exits
//! laid over it.
//!
//! The overlay is rebuilt after every edit (it's small: the project's rooms, and the stock
//! rooms its exits touch). A room the project installed before is in the database under its
//! compiled number; that copy is hidden, and exits into it lead to the project's room.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use silvermere_types::enums::RoomType;
use silvermere_world::compile::{desc_lines, direction, parse_key};
use silvermere_world::model::Claims;

use crate::data::Key;
use crate::data::{Atlas, ExitRow, Room};
use crate::project::{Project, is_ours};

pub struct World {
    pub stock: Arc<Atlas>,
    /// The project's rooms, and stock rooms its exits change.
    rooms: HashMap<Key, Room>,
    /// Installed copies of the project's rooms.
    hidden: HashSet<Key>,
    /// An installed copy's number to the project room it is.
    claimed: HashMap<Key, Key>,
    /// A project room to the number it was compiled to.
    numbers: HashMap<Key, Key>,
    /// A project room's builder name.
    names: HashMap<Key, String>,
    /// Exits into rooms from the overlay's rooms.
    entrances: HashMap<Key, Vec<(Key, usize)>>,
    ours_by_map: BTreeMap<u32, Vec<Key>>,
}

pub fn room_type(kind: &str) -> Option<RoomType> {
    RoomType::ALL
        .iter()
        .copied()
        .find(|t| format!("{t:?}").eq_ignore_ascii_case(kind))
}

impl World {
    pub fn new(stock: Arc<Atlas>, project: &Project, claims: &Claims) -> World {
        let mut w = World {
            stock,
            rooms: HashMap::new(),
            hidden: HashSet::new(),
            claimed: HashMap::new(),
            numbers: HashMap::new(),
            names: HashMap::new(),
            entrances: HashMap::new(),
            ours_by_map: BTreeMap::new(),
        };
        for (name, num) in &claims.rooms {
            let (Some(k), Some((m, r))) = (project.key(name), parse_key(num)) else {
                continue;
            };
            let num = Key { map: m, room: r };
            if w.stock.room(num).is_some() {
                w.hidden.insert(num);
                w.claimed.insert(num, k);
            }
            w.numbers.insert(k, num);
        }
        // stock rooms leading into an installed copy lose that exit; the project's exits put
        // it back, to the project's room
        let hidden_set = w.hidden.clone();
        for &h in &hidden_set {
            let from: Vec<Key> = w
                .stock
                .entrances
                .get(&h)
                .into_iter()
                .flatten()
                .map(|(f, _)| *f)
                .filter(|f| !w.hidden.contains(f))
                .collect();
            for f in from {
                if let Some(r) = w.own(f) {
                    r.exits.retain(|e| !hidden_set.contains(&e.target));
                }
            }
        }
        for a in project.areas() {
            for r in &a.room {
                let Some(k) = project.key(&r.name) else {
                    continue;
                };
                let like = parse_key(&r.like)
                    .and_then(|(m, n)| w.stock.room(Key { map: m, room: n }))
                    .cloned();
                let base = like.as_ref();
                let room = Room {
                    name: r.title.clone(),
                    desc: desc_lines(&r.desc).iter().map(|l| l.to_string()).collect(),
                    room_type: r
                        .kind
                        .as_deref()
                        .and_then(room_type)
                        .or(base.map(|b| b.room_type))
                        .unwrap_or(RoomType::Normal),
                    light: base.map_or(0, |b| b.light),
                    shop: 0,
                    specmon: r.npc.map_or(0, i64::from),
                    cmdtext: 0,
                    max_monsters: i64::from(r.max_monsters),
                    mon_group: r
                        .mon_group
                        .map(i64::from)
                        .or(base.map(|b| b.mon_group))
                        .unwrap_or(0),
                    min_level: r
                        .min_level
                        .map(i64::from)
                        .or(base.map(|b| b.min_level))
                        .unwrap_or(0),
                    max_level: r
                        .max_level
                        .map(i64::from)
                        .or(base.map(|b| b.max_level))
                        .unwrap_or(0),
                    gen_monster: r.gen_monster.map_or(0, i64::from),
                    exits: Vec::new(),
                };
                w.rooms.insert(k, room);
                w.names.insert(k, r.name.clone());
                w.ours_by_map.entry(k.map).or_default().push(k);
            }
        }
        for a in project.areas() {
            for x in &a.exit {
                let (Some(from), Some(to), Some(d)) = (
                    project.end_key(&x.from, a.area.map),
                    project.end_key(&x.to, a.area.map),
                    direction(&x.dir),
                ) else {
                    continue;
                };
                let put = |w: &mut World, from: Key, d, to: Key| {
                    if let Some(r) = w.own(from) {
                        r.exits.retain(|e| e.dir != d);
                        r.exits.push(ExitRow {
                            dir: d,
                            target: to,
                            kind: silvermere_types::enums::ExitType::Normal,
                            par: [0; 4],
                        });
                    }
                };
                put(&mut w, from, d, to);
                if !x.one_way
                    && let Some(back) = d.reverse()
                {
                    put(&mut w, to, back, from);
                }
            }
        }
        for (k, r) in &w.rooms {
            for (i, e) in r.exits.iter().enumerate() {
                w.entrances.entry(e.target).or_default().push((*k, i));
            }
        }
        for list in w.entrances.values_mut() {
            list.sort();
        }
        w
    }

    /// A room of the overlay's own, copied from stock the first time.
    fn own(&mut self, k: Key) -> Option<&mut Room> {
        if !self.rooms.contains_key(&k) {
            let r = self.stock.room(k)?.clone();
            self.rooms.insert(k, r);
        }
        self.rooms.get_mut(&k)
    }

    pub fn room(&self, k: Key) -> Option<&Room> {
        if self.hidden.contains(&k) {
            return None;
        }
        self.rooms.get(&k).or_else(|| self.stock.room(k))
    }

    pub fn contains(&self, k: Key) -> bool {
        self.room(k).is_some()
    }

    /// The exits leading into `k`: (from, index into its exits).
    pub fn entrances(&self, k: Key) -> Vec<(Key, usize)> {
        let mut out: Vec<(Key, usize)> = self
            .stock
            .entrances
            .get(&k)
            .into_iter()
            .flatten()
            .filter(|(f, _)| !self.rooms.contains_key(f) && !self.hidden.contains(f))
            .copied()
            .collect();
        out.extend(self.entrances.get(&k).into_iter().flatten().copied());
        out
    }

    /// A key typed or searched for: an installed copy's number means the project's room.
    pub fn resolve(&self, k: Key) -> Key {
        self.claimed.get(&k).copied().unwrap_or(k)
    }

    /// The builder name of a project room.
    pub fn name(&self, k: Key) -> Option<&str> {
        self.names.get(&k).map(String::as_str)
    }

    /// The number a project room was last compiled to.
    pub fn number(&self, k: Key) -> Option<Key> {
        self.numbers.get(&k).copied()
    }

    /// What a label on the map says: the room number, or a project room's name.
    pub fn short(&self, k: Key) -> String {
        match self.name(k) {
            Some(n) => n.to_string(),
            None => k.room.to_string(),
        }
    }

    /// How a key reads: `1/297`, or a project room's name (with its number, once compiled).
    pub fn key_text(&self, k: Key) -> String {
        match (self.name(k), self.number(k)) {
            (Some(n), Some(num)) => format!("{n} ({num})"),
            (Some(n), None) => format!("{n} (new)"),
            _ => k.to_string(),
        }
    }

    /// `"1/297 Bank of Godfrey"`.
    pub fn label(&self, k: Key) -> String {
        match self.room(k) {
            Some(r) => format!("{} {}", self.key_text(k), r.name),
            None => format!("{k} (no such room)"),
        }
    }

    pub fn room_count(&self) -> usize {
        self.stock.rooms.len() - self.hidden.len() + self.names.len()
    }

    pub fn map_count(&self) -> usize {
        self.stock.maps.len()
    }

    pub fn map_len(&self, map: u32) -> usize {
        self.stock.maps.get(&map).map_or(0, |m| m.len())
            + self.ours_by_map.get(&map).map_or(0, |m| m.len())
    }

    /// Rooms whose key, name or builder name contains `query`, at most `limit`; the
    /// project's first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Key> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Key> = self
            .ours_by_map
            .values()
            .flatten()
            .filter(|k| {
                self.names[k].to_lowercase().contains(&q)
                    || self
                        .room(**k)
                        .is_some_and(|r| r.name.to_lowercase().contains(&q))
            })
            .copied()
            .collect();
        for k in self.stock.search(&q, limit + self.hidden.len()) {
            if out.len() >= limit {
                break;
            }
            let k = self.resolve(k);
            if !out.contains(&k) && self.contains(k) {
                out.push(k);
            }
        }
        out.truncate(limit);
        out
    }

    pub fn is_ours(&self, k: Key) -> bool {
        is_ours(k)
    }
}
