//! Grid positions for stock rooms, which have none.
//!
//! A map's rooms are placed as they're first walked: each room one cell from the room it was
//! reached from, in the exit's direction (up and down a level); where the geometry doesn't
//! close and the cell is taken, the nearest free cell. Once placed a room keeps its cell, so
//! walking further never moves what's already on screen, and the positions are saved per map
//! ([`crate::cache`]). A room moved by hand is **pinned**: re-laying out a map leaves it.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::math::IVec3;
use silvermere_types::enums::Direction;

use crate::data::Key;
use crate::world::World;

/// One cell in a direction: x east, y up, z south (north is -z).
pub fn offset(d: Direction) -> IVec3 {
    match d {
        Direction::North => IVec3::new(0, 0, -1),
        Direction::South => IVec3::new(0, 0, 1),
        Direction::East => IVec3::new(1, 0, 0),
        Direction::West => IVec3::new(-1, 0, 0),
        Direction::NorthEast => IVec3::new(1, 0, -1),
        Direction::NorthWest => IVec3::new(-1, 0, -1),
        Direction::SouthEast => IVec3::new(1, 0, 1),
        Direction::SouthWest => IVec3::new(-1, 0, 1),
        Direction::Up => IVec3::new(0, 1, 0),
        Direction::Down => IVec3::new(0, -1, 0),
        Direction::Unknown(_) => IVec3::ZERO,
    }
}

/// One map's positions.
#[derive(Default, Clone)]
pub struct MapLayout {
    pub pos: HashMap<u32, IVec3>,
    taken: HashMap<IVec3, u32>,
    pub pinned: HashSet<u32>,
    /// Changed since it was last saved.
    pub dirty: bool,
}

impl MapLayout {
    pub fn from_parts(pos: HashMap<u32, IVec3>, pinned: HashSet<u32>) -> Self {
        let taken = pos.iter().map(|(r, c)| (*c, *r)).collect();
        MapLayout {
            pos,
            taken,
            pinned,
            dirty: false,
        }
    }

    fn put(&mut self, room: u32, cell: IVec3) {
        if let Some(old) = self.pos.insert(room, cell) {
            self.taken.remove(&old);
        }
        self.taken.insert(cell, room);
        self.dirty = true;
    }

    /// Moves `room` to `cell` by hand, swapping with whatever is there, and pins it.
    pub fn move_to(&mut self, room: u32, cell: IVec3) {
        let Some(&from) = self.pos.get(&room) else {
            return;
        };
        if from == cell {
            return;
        }
        if let Some(&other) = self.taken.get(&cell) {
            self.taken.remove(&cell);
            self.taken.insert(from, other);
            self.pos.insert(other, from);
        } else {
            self.taken.remove(&from);
        }
        self.taken.insert(cell, room);
        self.pos.insert(room, cell);
        self.pinned.insert(room);
        self.dirty = true;
    }

    /// Forgets every position but the pinned ones.
    pub fn clear_unpinned(&mut self) {
        let pinned = &self.pinned;
        self.pos.retain(|r, _| pinned.contains(r));
        self.taken = self.pos.iter().map(|(r, c)| (*c, *r)).collect();
        self.dirty = true;
    }

    /// Puts a room where its own position says (a project room's `at`): whatever stood there
    /// gives way and is placed again as it's next walked to.
    pub fn fix(&mut self, room: u32, cell: IVec3) {
        if self.pos.get(&room) == Some(&cell) {
            return;
        }
        if let Some(&other) = self.taken.get(&cell)
            && other != room
        {
            self.pos.remove(&other);
            self.taken.remove(&cell);
        }
        self.put(room, cell);
    }

    /// Forgets a room's position (a deleted room).
    pub fn forget(&mut self, room: u32) {
        if let Some(c) = self.pos.remove(&room) {
            self.taken.remove(&c);
        }
        self.pinned.remove(&room);
    }

    /// The room in a cell.
    pub fn at(&self, cell: IVec3) -> Option<u32> {
        self.taken.get(&cell).copied()
    }

    /// The free cell closest to `want`, preferring its own level.
    pub fn nearest_free(&self, want: IVec3) -> IVec3 {
        if !self.taken.contains_key(&want) {
            return want;
        }
        for r in 1..=24i32 {
            let mut best: Option<(i32, IVec3)> = None;
            for dy in -r..=r {
                for dz in -r..=r {
                    for dx in -r..=r {
                        if dx.abs().max(dy.abs()).max(dz.abs()) != r {
                            continue;
                        }
                        let c = want + IVec3::new(dx, dy, dz);
                        if self.taken.contains_key(&c) {
                            continue;
                        }
                        // a level away costs more than a step sideways
                        let cost = dx * dx + dz * dz + 4 * dy * dy;
                        if best.is_none_or(|(b, _)| cost < b) {
                            best = Some((cost, c));
                        }
                    }
                }
            }
            if let Some((_, c)) = best {
                return c;
            }
        }
        want
    }

    /// A cell for a room joined to nothing placed: clear of everything on the map.
    fn island(&self) -> IVec3 {
        match self.pos.values().map(|c| c.x).max() {
            None => IVec3::ZERO,
            Some(x) => IVec3::new(x + 6, 0, 0),
        }
    }
}

/// A room in the window around the centre.
#[derive(Debug, Clone, Copy)]
pub struct Shown {
    pub key: Key,
    /// Steps from the centre.
    pub depth: u32,
    /// One step past the window: drawn, but its own exits aren't walked.
    pub edge: bool,
}

/// The neighbours of a room on its own map, either way: (neighbour, its cell offset from
/// the room).
fn neighbours(world: &World, k: Key) -> Vec<(Key, IVec3)> {
    let mut out = Vec::new();
    if let Some(r) = world.room(k) {
        for e in &r.exits {
            if e.target.map == k.map && e.target != k {
                out.push((e.target, offset(e.dir)));
            }
        }
    }
    for (from, i) in world.entrances(k) {
        if from.map == k.map
            && from != k
            && let Some(e) = world.room(from).and_then(|r| r.exits.get(i))
        {
            out.push((from, -offset(e.dir)));
        }
    }
    out
}

/// Walks `radius` steps from `center` (exits either way, on its map), placing every room
/// that has no cell yet, and returns the rooms in the window.
pub fn window(world: &World, layout: &mut MapLayout, center: Key, radius: u32) -> Vec<Shown> {
    let mut shown = Vec::new();
    if world.room(center).is_none() {
        return shown;
    }
    if !layout.pos.contains_key(&center.room) {
        let cell = layout.island();
        let cell = layout.nearest_free(cell);
        layout.put(center.room, cell);
    }
    let mut seen = HashSet::from([center]);
    let mut queue = VecDeque::from([(center, 0u32)]);
    while let Some((k, d)) = queue.pop_front() {
        let edge = d > radius;
        shown.push(Shown {
            key: k,
            depth: d,
            edge,
        });
        if edge {
            continue;
        }
        let here = layout.pos[&k.room];
        for (n, off) in neighbours(world, k) {
            if !world.contains(n) || !seen.insert(n) {
                continue;
            }
            if !layout.pos.contains_key(&n.room) {
                let cell = layout.nearest_free(here + off);
                layout.put(n.room, cell);
            }
            queue.push_back((n, d + 1));
        }
    }
    shown
}

/// Whether an exit is drawn where its direction says: the target one cell that way.
pub fn fits(layout: &MapLayout, from: Key, d: Direction, to: Key) -> bool {
    from.map == to.map
        && match (layout.pos.get(&from.room), layout.pos.get(&to.room)) {
            (Some(&a), Some(&b)) => b - a == offset(d),
            _ => false,
        }
}
