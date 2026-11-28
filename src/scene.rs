//! The 3D scene: rooms as cubes, exits as pipes, exits to other maps as stubs; clicking and
//! hovering them; highlighting the selection.

use std::collections::{BTreeMap, HashMap};

use bevy::picking::prelude::*;
use bevy::prelude::*;
use silvermere_types::enums::{ExitType, RoomType};

use crate::data::{Key, Room};
use crate::layout::{self, offset};
use crate::project::is_ours;
use crate::world::World;
use crate::{Link, Orbit, Rebuild, Sel, Viewer, cache, cell_pos};

#[derive(Component)]
pub struct SceneItem;

#[derive(Component, Clone, Copy)]
pub struct Pick(pub Sel);

/// A mesh's own material and its colour at rest.
#[derive(Component)]
pub struct Look {
    mat: Handle<StandardMaterial>,
    base: Color,
    /// One of the editor's rooms: it glows a little.
    ours: bool,
    /// A marker that the walk goes on past here: drawn faint.
    faint: bool,
}

pub fn room_color(r: &Room) -> Color {
    let base = match r.room_type {
        RoomType::Normal => Color::srgb(0.45, 0.62, 0.85),
        RoomType::Shop => Color::srgb(0.95, 0.75, 0.25),
        RoomType::Arena | RoomType::Colliseum => Color::srgb(0.90, 0.30, 0.25),
        RoomType::Lair => Color::srgb(0.65, 0.30, 0.75),
        RoomType::Hotel => Color::srgb(0.40, 0.80, 0.55),
        RoomType::Jail => Color::srgb(0.55, 0.55, 0.55),
        _ => Color::srgb(0.30, 0.80, 0.80),
    };
    if r.light < 0 { base.darker(0.25) } else { base }
}

pub fn kind_color(k: ExitType, fits: bool) -> Color {
    match k {
        ExitType::Normal if fits => Color::srgb(0.80, 0.82, 0.86),
        ExitType::Normal => Color::srgb(0.95, 0.90, 0.30),
        ExitType::Key | ExitType::Door | ExitType::Gate => Color::srgb(0.95, 0.55, 0.20),
        ExitType::Hidden | ExitType::Spell => Color::srgb(0.50, 0.50, 0.95),
        ExitType::Text | ExitType::Action | ExitType::RemoteAction => Color::srgb(0.30, 0.90, 0.60),
        ExitType::Class | ExitType::Race | ExitType::Level | ExitType::Alignment => {
            Color::srgb(0.95, 0.35, 0.65)
        }
        ExitType::BlockGuard => Color::srgb(0.90, 0.25, 0.25),
        ExitType::MapChange => Color::srgb(1.0, 1.0, 1.0),
        _ => Color::srgb(0.70, 0.45, 0.95),
    }
}

impl Link {
    pub fn two_way(&self) -> bool {
        self.exits.iter().any(|(f, _)| *f == self.a) && self.exits.iter().any(|(f, _)| *f == self.b)
    }
}

/// The exit kind a pipe is coloured by: the first that isn't plain.
fn link_kind(atlas: &World, l: &Link) -> ExitType {
    l.exits
        .iter()
        .filter_map(|(f, i)| atlas.room(*f)?.exits.get(*i).map(|e| e.kind))
        .find(|k| *k != ExitType::Normal)
        .unwrap_or(ExitType::Normal)
}

/// Walks the window, lays out what's new, and redraws the scene.
#[allow(clippy::too_many_arguments)]
pub fn rebuild(
    mut commands: Commands,
    mut v: ResMut<Viewer>,
    mut orbit: ResMut<Orbit>,
    old: Query<Entity, With<SceneItem>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(why) = v.rebuild.take() else { return };
    for e in &old {
        commands.entity(e).despawn();
    }
    let v = &mut *v;
    let center = v.center;
    if !v.layouts.contains_key(&center.map) {
        let l = cache::load(&v.layout_dir, center.map).unwrap_or_else(|e| {
            v.status = Some(format!(
                "the saved layout couldn't be read ({e}); starting afresh"
            ));
            Default::default()
        });
        v.layouts.insert(center.map, l);
    }
    let atlas = v.world.clone();
    let lay = v.layouts.get_mut(&center.map).expect("loaded above");
    // the editor's rooms sit where they say
    for a in v.project.areas() {
        if a.area.map != center.map {
            continue;
        }
        for r in &a.room {
            if let Some(k) = v.project.key(&r.name) {
                lay.fix(k.room, IVec3::from_array(r.at));
            }
        }
    }
    let shown = layout::window(&atlas, lay, center, v.radius);
    let lay = &*lay;

    // pipes: one per pair of shown rooms; stubs for exits to other maps
    let shown_at: HashMap<Key, usize> = shown.iter().enumerate().map(|(i, s)| (s.key, i)).collect();
    let mut pairs: BTreeMap<(Key, Key), Link> = BTreeMap::new();
    let mut away: Vec<(Key, usize)> = Vec::new();
    for s in &shown {
        let Some(room) = atlas.room(s.key) else {
            continue;
        };
        for (i, e) in room.exits.iter().enumerate() {
            if e.target.map != s.key.map {
                away.push((s.key, i));
                continue;
            }
            if e.target == s.key || !shown_at.contains_key(&e.target) {
                continue;
            }
            let (a, b) = if s.key < e.target {
                (s.key, e.target)
            } else {
                (e.target, s.key)
            };
            let fits = layout::fits(lay, s.key, e.dir, e.target);
            let link = pairs.entry((a, b)).or_insert(Link {
                a,
                b,
                exits: Vec::new(),
                fits: true,
            });
            link.fits &= fits;
            if !link.exits.contains(&(s.key, i)) {
                link.exits.push((s.key, i));
            }
        }
    }
    let links: Vec<Link> = pairs.into_values().collect();

    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let ball = meshes.add(Sphere::new(0.28));
    let stub_ball = meshes.add(Sphere::new(0.34));
    let mut spawn = |commands: &mut Commands,
                     sel: Sel,
                     mesh: Handle<Mesh>,
                     base: Color,
                     faint: bool,
                     tf: Transform| {
        let mat = materials.add(StandardMaterial {
            base_color: base,
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.7,
            ..default()
        });
        commands
            .spawn((
                SceneItem,
                Pick(sel),
                Pickable::default(),
                Mesh3d(mesh),
                MeshMaterial3d(mat.clone()),
                Look {
                    mat,
                    base,
                    ours: matches!(sel, Sel::Room(k) if is_ours(k)),
                    faint,
                },
                tf,
            ))
            .observe(on_click)
            .observe(on_over)
            .observe(on_out);
    };

    for s in &shown {
        let (Some(room), Some(cell)) = (atlas.room(s.key), lay.pos.get(&s.key.room)) else {
            continue;
        };
        let (mesh, base) = if s.edge {
            (ball.clone(), Color::srgb(0.55, 0.57, 0.62))
        } else {
            (cube.clone(), room_color(room))
        };
        spawn(
            &mut commands,
            Sel::Room(s.key),
            mesh,
            base,
            s.edge,
            Transform::from_translation(cell_pos(*cell)),
        );
    }
    for (i, l) in links.iter().enumerate() {
        let (Some(&ca), Some(&cb)) = (lay.pos.get(&l.a.room), lay.pos.get(&l.b.room)) else {
            continue;
        };
        let (a, b) = (cell_pos(ca), cell_pos(cb));
        let along = b - a;
        let len = along.length();
        if len < 0.01 {
            continue;
        }
        let radius = if l.two_way() { 0.09 } else { 0.05 };
        spawn(
            &mut commands,
            Sel::Link(i),
            meshes.add(Cylinder::new(radius, len)),
            kind_color(link_kind(&atlas, l), l.fits),
            false,
            Transform::from_translation((a + b) / 2.0)
                .with_rotation(Quat::from_rotation_arc(Vec3::Y, along / len)),
        );
    }
    // an exit to another map: a short white stub the exit's way, ending in a ball
    let stub = meshes.add(Cylinder::new(0.05, 1.0));
    for &(k, i) in &away {
        let (Some(e), Some(&c)) = (
            atlas.room(k).and_then(|r| r.exits.get(i)),
            lay.pos.get(&k.room),
        ) else {
            continue;
        };
        let dir = offset(e.dir).as_vec3();
        let dir = if dir == Vec3::ZERO {
            Vec3::Y
        } else {
            dir.normalize()
        };
        let from = cell_pos(c);
        let color = Color::srgb(1.0, 1.0, 1.0);
        spawn(
            &mut commands,
            Sel::Away(k, i),
            stub.clone(),
            color,
            false,
            Transform::from_translation(from + dir * 1.0)
                .with_rotation(Quat::from_rotation_arc(Vec3::Y, dir)),
        );
        spawn(
            &mut commands,
            Sel::Away(k, i),
            stub_ball.clone(),
            color,
            false,
            Transform::from_translation(from + dir * 1.5),
        );
    }

    if why == Rebuild::Recenter
        && let Some(c) = lay.pos.get(&center.room)
    {
        orbit.target = cell_pos(*c);
    }
    // a selection that's gone from the scene is dropped
    if let Some(sel) = v.selected {
        let keep = match sel {
            Sel::Room(k) | Sel::Away(k, _) => shown_at.contains_key(&k),
            Sel::Link(i) => i < links.len(),
        };
        if !keep {
            v.selected = None;
        }
    }
    v.hovered = None;
    v.shown = shown;
    v.shown_at = shown_at;
    v.links = links;
}

fn on_click(
    ev: On<PointerClick>,
    picks: Query<&Pick>,
    mut v: ResMut<Viewer>,
    mut orbit: ResMut<Orbit>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(p) = picks.get(ev.entity) else { return };
    v.selected = Some(p.0);
    if ev.count < 2 {
        return;
    }
    // a double click walks from a room, or through an exit to another map
    let to = match p.0 {
        Sel::Room(k) => Some(k),
        Sel::Away(k, i) => v
            .world
            .room(k)
            .and_then(|r| r.exits.get(i))
            .map(|e| e.target),
        Sel::Link(_) => None,
    };
    if let Some(k) = to {
        v.go(k);
        if let Some(p) = v.world_pos(k) {
            orbit.target = p;
        }
    }
}

fn on_over(ev: On<PointerOver>, picks: Query<&Pick>, mut v: ResMut<Viewer>) {
    if let Ok(p) = picks.get(ev.entity) {
        v.hovered = Some(p.0);
    }
}

fn on_out(ev: On<PointerOut>, picks: Query<&Pick>, mut v: ResMut<Viewer>) {
    if let Ok(p) = picks.get(ev.entity)
        && v.hovered == Some(p.0)
    {
        v.hovered = None;
    }
}

/// Highlights the selection and the hovered thing; fades other levels when isolating one.
pub fn style(
    v: Res<Viewer>,
    items: Query<(&Pick, &Look)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let level = if v.isolate_level {
        v.selected_level()
    } else {
        None
    };
    for (pick, look) in &items {
        let on_level = level.is_none_or(|y| match pick.0 {
            Sel::Room(k) | Sel::Away(k, _) => v.cell(k).is_some_and(|c| c.y == y),
            Sel::Link(i) => v.links.get(i).is_some_and(|l| {
                [l.a, l.b]
                    .iter()
                    .any(|k| v.cell(*k).is_some_and(|c| c.y == y))
            }),
        });
        let alpha = if on_level { 1.0 } else { 0.10 };
        let color = look
            .base
            .with_alpha(if look.faint { alpha * 0.35 } else { alpha });
        let emissive = if v.selected == Some(pick.0) {
            LinearRgba::rgb(0.9, 0.9, 0.9)
        } else if v.hovered == Some(pick.0) {
            LinearRgba::rgb(0.25, 0.25, 0.25)
        } else if look.ours {
            LinearRgba::rgb(0.22, 0.20, 0.08)
        } else {
            LinearRgba::BLACK
        };
        if materials
            .get(&look.mat)
            .is_some_and(|m| m.base_color == color && m.emissive == emissive)
        {
            continue;
        }
        if let Some(mut m) = materials.get_mut(&look.mat) {
            m.base_color = color;
            m.emissive = emissive;
        }
    }
}
