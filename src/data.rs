//! The world as read from a silvermere database, opened read-only.
//!
//! Every room of every map is read once at start (the stock world is about 27,000 rooms),
//! with its exits, so walking and searching never touch the database again. A room's script
//! text is read when the room is selected.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use rusqlite::{Connection, OpenFlags};
use silvermere_types::enums::{Direction, ExitType, RoomType};

/// A room key: map and room number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub map: u32,
    pub room: u32,
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.map, self.room)
    }
}

impl Key {
    /// `"1/297"`, as the game's `/room` prints it; or `"297"`, a room on `map`.
    pub fn parse(s: &str, map: u32) -> Option<Key> {
        let s = s.trim();
        match s.split_once('/') {
            Some((m, r)) => Some(Key {
                map: m.trim().parse().ok()?,
                room: r.trim().parse().ok()?,
            }),
            None => Some(Key {
                map,
                room: s.parse().ok()?,
            }),
        }
    }
}

/// One used exit slot.
#[derive(Debug, Clone)]
pub struct ExitRow {
    pub dir: Direction,
    /// The room it leads to: on the same map, or on map `par1` for a Map Change.
    pub target: Key,
    pub kind: ExitType,
    pub par: [i64; 4],
}

/// A room as the editor shows it.
#[derive(Debug, Clone)]
pub struct Room {
    pub name: String,
    pub desc: Vec<String>,
    pub room_type: RoomType,
    pub light: i64,
    pub shop: i64,
    pub specmon: i64,
    pub cmdtext: i64,
    pub max_monsters: i64,
    /// The monster group its random monsters come from, and their level range.
    pub mon_group: i64,
    pub min_level: i64,
    pub max_level: i64,
    /// One known monster it makes instead of the group's.
    pub gen_monster: i64,
    pub exits: Vec<ExitRow>,
}

/// A known monster, as the room form picks it.
#[derive(Debug, Clone)]
pub struct Monster {
    pub name: String,
    /// The group (`MonsterType` code) it spawns in.
    pub montype: i64,
    /// Its generation level, which a room's level range picks by.
    pub genindex: i64,
    pub level: i64,
}

/// Every room, indexed for walking and searching.
pub struct Atlas {
    pub rooms: HashMap<Key, Room>,
    /// The rooms on each map, in number order.
    pub maps: BTreeMap<u32, Vec<Key>>,
    /// The exits leading into each room: (from, index into its exits).
    pub entrances: HashMap<Key, Vec<(Key, usize)>>,
    shops: HashMap<i64, String>,
    pub monsters: BTreeMap<i64, Monster>,
    db: Mutex<Connection>,
    scripts: Mutex<HashMap<i64, String>>,
}

fn open(path: &str) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

impl Atlas {
    /// Reads every room of the database at `path`.
    pub fn load(path: &str) -> Result<Atlas, String> {
        let db = open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut by_id: HashMap<i64, Key> = HashMap::new();
        let mut rooms: HashMap<Key, Room> = HashMap::new();
        {
            let mut stmt = db
                .prepare(
                    "SELECT id, map, room, name, desc0, desc1, desc2, desc3, desc4, desc5, desc6,
                            room_type, light, shopnum, specmon, cmdtext, maxmonsters,
                            mongroup, minlevel, maxlevel, genmonster
                     FROM rooms",
                )
                .map_err(err)?;
            let rows = stmt
                .query_map([], |r| {
                    let mut desc: Vec<String> = (4..=10)
                        .map(|i| r.get::<_, String>(i))
                        .collect::<rusqlite::Result<_>>()?;
                    while desc.last().is_some_and(|l| l.trim().is_empty()) {
                        desc.pop();
                    }
                    Ok((
                        r.get::<_, i64>(0)?,
                        Key {
                            map: r.get(1)?,
                            room: r.get(2)?,
                        },
                        Room {
                            name: r.get(3)?,
                            desc,
                            room_type: RoomType::from_code(r.get::<_, u16>(11)?),
                            light: r.get(12)?,
                            shop: r.get(13)?,
                            specmon: r.get(14)?,
                            cmdtext: r.get(15)?,
                            max_monsters: r.get(16)?,
                            mon_group: r.get(17)?,
                            min_level: r.get(18)?,
                            max_level: r.get(19)?,
                            gen_monster: r.get(20)?,
                            exits: Vec::new(),
                        },
                    ))
                })
                .map_err(err)?;
            for row in rows {
                let (id, key, room) = row.map_err(err)?;
                by_id.insert(id, key);
                rooms.insert(key, room);
            }
        }
        {
            let mut stmt = db
                .prepare(
                    "SELECT room_id, slot, target, exit_type, par1, par2, par3, par4
                     FROM room_exits WHERE target <> 0 ORDER BY room_id, slot",
                )
                .map_err(err)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, u16>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, u16>(3)?,
                        [
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                            r.get::<_, i64>(6)?,
                            r.get::<_, i64>(7)?,
                        ],
                    ))
                })
                .map_err(err)?;
            for row in rows {
                let (id, slot, target, kind, par) = row.map_err(err)?;
                let Some(&from) = by_id.get(&id) else {
                    continue;
                };
                let kind = ExitType::from_code(kind);
                let map = if kind == ExitType::MapChange {
                    u32::try_from(par[0]).unwrap_or(from.map)
                } else {
                    from.map
                };
                if let Some(room) = rooms.get_mut(&from) {
                    room.exits.push(ExitRow {
                        dir: Direction::from_code(slot),
                        target: Key { map, room: target },
                        kind,
                        par,
                    });
                }
            }
        }
        let names = |sql: &str| -> Result<HashMap<i64, String>, String> {
            let mut stmt = db.prepare(sql).map_err(err)?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(err)?;
            rows.collect::<rusqlite::Result<_>>().map_err(err)
        };
        let shops = names("SELECT number, name FROM shops")?;
        let monsters = {
            let mut stmt = db
                .prepare("SELECT number, name, montype, genindex, level FROM monsters")
                .map_err(err)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        Monster {
                            name: r.get(1)?,
                            montype: r.get(2)?,
                            genindex: r.get(3)?,
                            level: r.get(4)?,
                        },
                    ))
                })
                .map_err(err)?;
            rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()
                .map_err(err)?
        };

        let mut maps: BTreeMap<u32, Vec<Key>> = BTreeMap::new();
        let mut entrances: HashMap<Key, Vec<(Key, usize)>> = HashMap::new();
        for (key, room) in &rooms {
            maps.entry(key.map).or_default().push(*key);
            for (i, e) in room.exits.iter().enumerate() {
                entrances.entry(e.target).or_default().push((*key, i));
            }
        }
        for keys in maps.values_mut() {
            keys.sort();
        }
        for list in entrances.values_mut() {
            list.sort();
        }
        Ok(Atlas {
            rooms,
            maps,
            entrances,
            shops,
            monsters,
            db: Mutex::new(db),
            scripts: Mutex::new(HashMap::new()),
        })
    }

    pub fn room(&self, k: Key) -> Option<&Room> {
        self.rooms.get(&k)
    }

    /// A text block's whole text (all its parts), read once and kept.
    pub fn script(&self, number: i64) -> String {
        if let Some(t) = self
            .scripts
            .lock()
            .ok()
            .and_then(|s| s.get(&number).cloned())
        {
            return t;
        }
        let text = self
            .db
            .lock()
            .ok()
            .and_then(|db| {
                let mut stmt = db
                    .prepare_cached("SELECT text FROM text_blocks WHERE number = ?1 ORDER BY part")
                    .ok()?;
                let parts = stmt
                    .query_map([number], |r| r.get::<_, String>(0))
                    .ok()?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .ok()?;
                Some(parts.concat())
            })
            .unwrap_or_default();
        if let Ok(mut s) = self.scripts.lock() {
            s.insert(number, text.clone());
        }
        text
    }

    /// The name of shop `n`.
    pub fn shop_name(&self, n: i64) -> String {
        self.shops
            .get(&n)
            .cloned()
            .unwrap_or_else(|| "(missing)".into())
    }

    /// The name of monster `n`.
    pub fn monster_name(&self, n: i64) -> String {
        self.monsters
            .get(&n)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "(missing)".into())
    }

    /// Rooms whose key or name contains `query` (ignoring case), at most `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Key> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for keys in self.maps.values() {
            for k in keys {
                if k.to_string() == q || self.rooms[k].name.to_lowercase().contains(&q) {
                    out.push(*k);
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// `"1/297 Bank of Godfrey"`.
    pub fn label(&self, k: Key) -> String {
        match self.room(k) {
            Some(r) => format!("{k} {}", r.name),
            None => format!("{k} (no such room)"),
        }
    }
}
