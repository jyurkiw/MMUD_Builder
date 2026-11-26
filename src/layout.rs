//! Grid positions for rooms that have none: each room goes one cell from the room that leads
//! to it, in the exit's direction (up and down a level). Where MajorMUD's geometry doesn't
//! close and the cell is taken, the room goes in the nearest free cell, and the exit is drawn
//! as a misfit.

use std::collections::HashMap;

use bevy::math::IVec3;
use silvermere_types::enums::Direction;

use crate::data::{Key, World};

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

pub fn place(world: &World) -> HashMap<Key, IVec3> {
    let mut pos: HashMap<Key, IVec3> = HashMap::new();
    let mut taken: HashMap<IVec3, Key> = HashMap::new();
    for &key in &world.order {
        let want = if key == world.start {
            IVec3::ZERO
        } else {
            desired(world, &pos, key).unwrap_or(IVec3::ZERO)
        };
        let cell = nearest_free(&taken, want);
        pos.insert(key, cell);
        taken.insert(cell, key);
    }
    pos
}

/// Where a placed neighbour says the room should be: through the neighbour's exit to it, or
/// back along the room's own exit to the neighbour.
fn desired(world: &World, pos: &HashMap<Key, IVec3>, key: Key) -> Option<IVec3> {
    for placed in &world.order {
        let Some(&p) = pos.get(placed) else { continue };
        if let Some(e) = world.rooms[placed].exits.iter().find(|e| e.target == key) {
            return Some(p + offset(e.dir));
        }
    }
    let room = &world.rooms[&key];
    room.exits
        .iter()
        .find_map(|e| pos.get(&e.target).map(|&p| p - offset(e.dir)))
}

/// The free cell closest to `want`, preferring its own level.
fn nearest_free(taken: &HashMap<IVec3, Key>, want: IVec3) -> IVec3 {
    if !taken.contains_key(&want) {
        return want;
    }
    for r in 1..=12i32 {
        let mut best: Option<(i32, IVec3)> = None;
        for dy in -r..=r {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dy.abs()).max(dz.abs()) != r {
                        continue;
                    }
                    let c = want + IVec3::new(dx, dy, dz);
                    if taken.contains_key(&c) {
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

/// Whether an exit is drawn where its direction says: the target one cell that way.
pub fn fits(pos: &HashMap<Key, IVec3>, from: Key, d: Direction, to: Key) -> bool {
    match (pos.get(&from), pos.get(&to)) {
        (Some(&a), Some(&b)) => b - a == offset(d),
        _ => false,
    }
}
