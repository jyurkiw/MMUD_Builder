//! Rooms read from a silvermere database, opened read-only.
//!
//! The walk starts at one room and follows exits breadth-first for `depth` steps. The rooms
//! one step past the edge are loaded too, marked `frontier`, so every drawn exit has a room
//! at its end.

use std::collections::{HashMap, VecDeque};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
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
    /// `"1/2140"`.
    pub fn parse(s: &str) -> Option<Key> {
        let (m, r) = s.trim().split_once('/')?;
        Some(Key {
            map: m.trim().parse().ok()?,
            room: r.trim().parse().ok()?,
        })
    }
}

/// One used exit slot.
#[derive(Debug, Clone)]
pub struct ExitRow {
    pub dir: Direction,
    /// A room on the same map.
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
    pub shop: Option<(i64, String)>,
    pub specmon: Option<(i64, String)>,
    pub script: Option<(i64, String)>,
    pub max_monsters: i64,
    pub exits: Vec<ExitRow>,
    /// Steps from the start room.
    pub depth: u32,
    /// Loaded only because an exit at the walk's edge leads here; its own exits aren't walked.
    pub frontier: bool,
}

pub struct World {
    pub start: Key,
    pub rooms: HashMap<Key, Room>,
    /// Rooms in the order the walk reached them.
    pub order: Vec<Key>,
}

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

fn read_room(db: &Connection, key: Key) -> rusqlite::Result<Option<Room>> {
    let row = db
        .query_row(
            "SELECT id, name, desc0, desc1, desc2, desc3, desc4, desc5, desc6, room_type, light,
                    shopnum, specmon, cmdtext, maxmonsters
             FROM rooms WHERE map = ?1 AND room = ?2",
            (key.map, key.room),
            |r| {
                let desc: Vec<String> = (2..=8)
                    .map(|i| r.get::<_, String>(i))
                    .collect::<rusqlite::Result<_>>()?;
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    desc,
                    r.get::<_, i64>(9)?,
                    r.get::<_, i64>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, i64>(12)?,
                    r.get::<_, i64>(13)?,
                    r.get::<_, i64>(14)?,
                ))
            },
        )
        .optional()?;
    let Some((id, name, mut desc, room_type, light, shop, specmon, cmdtext, max_monsters)) = row
    else {
        return Ok(None);
    };
    while desc.last().is_some_and(|l| l.trim().is_empty()) {
        desc.pop();
    }
    let mut stmt = db.prepare_cached(
        "SELECT slot, target, exit_type, par1, par2, par3, par4 FROM room_exits
         WHERE room_id = ?1 AND target <> 0 ORDER BY slot",
    )?;
    let exits = stmt
        .query_map([id], |r| {
            Ok(ExitRow {
                dir: Direction::from_code(r.get::<_, u16>(0)?),
                target: Key {
                    map: key.map,
                    room: r.get(1)?,
                },
                kind: ExitType::from_code(r.get::<_, u16>(2)?),
                par: [r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?],
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let named = |sql: &str, n: i64| -> rusqlite::Result<Option<(i64, String)>> {
        if n == 0 {
            return Ok(None);
        }
        let name: Option<String> = db.query_row(sql, [n], |r| r.get(0)).optional()?;
        Ok(Some((n, name.unwrap_or_else(|| "(missing)".into()))))
    };
    let script = if cmdtext == 0 {
        None
    } else {
        let mut stmt =
            db.prepare_cached("SELECT text FROM text_blocks WHERE number = ?1 ORDER BY part")?;
        let text: String = stmt
            .query_map([cmdtext], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .concat();
        Some((cmdtext, text))
    };
    Ok(Some(Room {
        name,
        desc,
        room_type: RoomType::from_code(room_type as u16),
        light,
        shop: named("SELECT name FROM shops WHERE number = ?1", shop)?,
        specmon: named("SELECT name FROM monsters WHERE number = ?1", specmon)?,
        script,
        max_monsters,
        exits,
        depth: 0,
        frontier: false,
    }))
}

/// Walks the exits from `start` for `depth` steps.
pub fn walk(db: &Connection, start: Key, depth: u32) -> Result<World, String> {
    let mut rooms = HashMap::new();
    let mut order = Vec::new();
    let mut queue = VecDeque::from([(start, 0u32)]);
    while let Some((key, d)) = queue.pop_front() {
        if rooms.contains_key(&key) {
            continue;
        }
        let Some(mut room) = read_room(db, key).map_err(|e| e.to_string())? else {
            if key == start {
                return Err(format!("no room {key} in this database"));
            }
            continue;
        };
        room.depth = d;
        room.frontier = d > depth;
        if !room.frontier {
            for e in &room.exits {
                if !rooms.contains_key(&e.target) {
                    queue.push_back((e.target, d + 1));
                }
            }
        }
        order.push(key);
        rooms.insert(key, room);
    }
    Ok(World {
        start,
        rooms,
        order,
    })
}
