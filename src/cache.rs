//! The layout cache: each map's room positions and pins, one TOML file per map in the
//! project's `layout/` folder (`layout/map-1.toml`). Editor-only: nothing here reaches the
//! game. Saved whenever a layout changes, so a map looks the same from one session to the
//! next.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy::math::IVec3;
use serde::{Deserialize, Serialize};

use crate::layout::MapLayout;

#[derive(Serialize, Deserialize, Default)]
struct MapFile {
    /// Rooms moved by hand, which a re-layout leaves where they are.
    #[serde(default)]
    pinned: Vec<u32>,
    /// Room number to `[x, y, z]`: x east, y up, z south.
    #[serde(default)]
    rooms: BTreeMap<String, [i32; 3]>,
}

fn file(dir: &Path, map: u32) -> PathBuf {
    dir.join(format!("map-{map}.toml"))
}

/// The saved layout of `map`, or an empty one.
pub fn load(dir: &Path, map: u32) -> Result<MapLayout, String> {
    let path = file(dir, map);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(MapLayout::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let f: MapFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let pos: HashMap<u32, IVec3> = f
        .rooms
        .iter()
        .filter_map(|(r, c)| Some((r.parse().ok()?, IVec3::from_array(*c))))
        .collect();
    let pinned: HashSet<u32> = f.pinned.into_iter().collect();
    Ok(MapLayout::from_parts(pos, pinned))
}

/// Writes `layout` as `map`'s file.
pub fn save(dir: &Path, map: u32, layout: &MapLayout) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the project's rooms keep their positions in their own files
    let stock = |r: &u32| *r < crate::project::OURS;
    let mut pinned: Vec<u32> = layout.pinned.iter().copied().filter(stock).collect();
    pinned.sort();
    let f = MapFile {
        pinned,
        rooms: layout
            .pos
            .iter()
            .filter(|(r, _)| stock(r))
            .map(|(r, c)| (format!("{r:05}"), c.to_array()))
            .collect(),
    };
    let text = format!(
        "# The editor's layout of map {map}: room positions, not game data.\n{}",
        toml::to_string(&f).map_err(|e| e.to_string())?
    );
    let path = file(dir, map);
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}
