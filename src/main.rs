//! MMUD_Builder: a world editor for silvermere. Every room of a silvermere database on a 3D
//! map, starting at the Bank of Godfrey (1/297), with the project's own rooms laid over it:
//! dug from any room, edited in the side panel, compiled into silvermere's content and
//! installed into a silvermere checkout.
//!
//! cargo run -- --db <copy of silvermere.db> [--start 1/297] [--radius 4] [--project .]
//!               [--silvermere <a silvermere checkout>]
//!
//! Right-drag orbits, middle-drag (or shift + right-drag) pans, the wheel zooms, left-click
//! selects, F frames the selection, Enter walks from it. Alt + arrows and Page Up / Page Down
//! move the selected room by hand (which pins a stock room).

mod build;
mod cache;
mod data;
mod edit;
mod layout;
mod project;
mod scene;
mod ui;
mod world;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::camera::CameraOutputMode;
use bevy::camera::visibility::RenderLayers;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::prelude::*;
use bevy::prelude::*;
use bevy::render::render_resource::BlendState;
use bevy::window::PrimaryWindow;
use bevy_egui::input::{egui_wants_any_keyboard_input, egui_wants_any_pointer_input};
use bevy_egui::{EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext};

use data::{Atlas, Key};
use layout::{MapLayout, Shown};
use project::Project;
use world::World;

/// The room the viewer opens on: the Bank of Godfrey, Silvermere's bank.
pub const SILVERMERE_BANK: Key = Key { map: 1, room: 297 };

/// World units between two grid cells, across and up.
pub const CELL: f32 = 3.0;
pub const LEVEL: f32 = 3.0;

pub fn cell_pos(c: IVec3) -> Vec3 {
    Vec3::new(c.x as f32 * CELL, c.y as f32 * LEVEL, c.z as f32 * CELL)
}

struct Args {
    db: String,
    start: Key,
    radius: u32,
    project: PathBuf,
    silvermere: Option<PathBuf>,
}

fn args() -> Args {
    let mut db = None;
    let mut start = SILVERMERE_BANK;
    let mut radius = 4;
    let mut project = PathBuf::from(".");
    let mut silvermere = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--db" => db = it.next(),
            "--start" => {
                start = it
                    .next()
                    .and_then(|s| Key::parse(&s, 1))
                    .unwrap_or(SILVERMERE_BANK)
            }
            "--radius" => radius = it.next().and_then(|r| r.parse().ok()).unwrap_or(radius),
            "--project" => project = it.next().map(PathBuf::from).unwrap_or(project),
            "--silvermere" => silvermere = it.next().map(PathBuf::from),
            other => {
                eprintln!("unknown argument `{other}`");
                std::process::exit(2);
            }
        }
    }
    let Some(db) = db else {
        eprintln!(
            "usage: mmud-builder --db <copy of silvermere.db> [--start 1/297] [--radius 4] \
             [--project .] [--silvermere <checkout>]"
        );
        std::process::exit(2);
    };
    Args {
        db,
        start,
        radius,
        project,
        silvermere,
    }
}

fn main() {
    let a = args();
    eprintln!("reading {} ...", a.db);
    let atlas = match Atlas::load(&a.db) {
        Ok(at) => at,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    eprintln!("{} rooms on {} maps", atlas.rooms.len(), atlas.maps.len());
    let project = match Project::load(&a.project) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "{} project rooms in {} area files",
        project.areas().map(|a| a.room.len()).sum::<usize>(),
        project.areas.len()
    );
    let mut viewer = Viewer::new(
        Arc::new(atlas),
        project,
        a.silvermere,
        a.db,
        a.project.join("layout"),
        a.radius,
    );
    let start = viewer.world.resolve(a.start);
    if viewer.world.room(start).is_none() {
        eprintln!(
            "no room {} in this database; starting at {SILVERMERE_BANK}",
            a.start
        );
        viewer.go(SILVERMERE_BANK);
    } else {
        viewer.go(start);
    }

    App::new()
        .insert_resource(ClearColor(Color::srgb(0.07, 0.08, 0.10)))
        .insert_resource(GlobalAmbientLight {
            brightness: 400.0,
            ..default()
        })
        .insert_resource(MeshPickingSettings {
            require_markers: true,
            ..default()
        })
        .insert_resource(viewer)
        .insert_resource(Orbit::default())
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "MMUD_Builder".into(),
                resolution: (1600, 950).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(MeshPickingPlugin)
        .add_plugins(EguiPlugin::default())
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                scene::rebuild,
                orbit_input.run_if(not(egui_wants_any_pointer_input)),
                keys.run_if(not(egui_wants_any_keyboard_input)),
                apply_orbit,
                scene::style,
                save_layouts,
                autosave,
            )
                .chain(),
        )
        .add_systems(EguiPrimaryContextPass, ui::ui)
        .run();
}

// ---------------------------------------------------------------------------------------
// State

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sel {
    Room(Key),
    /// A pipe between two shown rooms: index into `Viewer::links`.
    Link(usize),
    /// An exit to another map: the room and the index into its exits.
    Away(Key, usize),
}

/// Why the scene is redrawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebuild {
    /// A new centre: frame it.
    Recenter,
    /// The same view (a room moved, the layout redone): leave the camera.
    Redraw,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Labels {
    None,
    #[default]
    Numbers,
    Names,
}

/// A pair of shown rooms joined by one or two exits, drawn as one pipe.
#[derive(Debug, Clone)]
pub struct Link {
    pub a: Key,
    pub b: Key,
    /// The exits between them, either way: (from, index into its exits).
    pub exits: Vec<(Key, usize)>,
    pub fits: bool,
}

#[derive(Resource)]
pub struct Viewer {
    /// The stock world, as the database has it.
    pub atlas: Arc<Atlas>,
    /// The stock world with the project laid over it: what the map and panels show.
    pub world: Arc<World>,
    pub project: Project,
    /// The silvermere checkout Install writes into, as typed.
    pub silvermere: String,
    /// The last compile's or install's outcome, shown until closed.
    pub report: Option<build::Report>,
    /// The forms' own state.
    pub edit: edit::EditState,
    /// Counts the project's changes, for saving a moment after the last.
    pub edits: u64,
    pub db_path: String,
    pub layout_dir: PathBuf,
    pub layouts: HashMap<u32, MapLayout>,
    pub center: Key,
    pub radius: u32,
    pub rebuild: Option<Rebuild>,
    pub shown: Vec<Shown>,
    pub shown_at: HashMap<Key, usize>,
    pub links: Vec<Link>,
    pub selected: Option<Sel>,
    pub hovered: Option<Sel>,
    pub labels: Labels,
    pub isolate_level: bool,
    pub jump_text: String,
    pub search_text: String,
    pub results: Vec<Key>,
    pub status: Option<String>,
}

impl Viewer {
    fn new(
        atlas: Arc<Atlas>,
        project: Project,
        silvermere: Option<PathBuf>,
        db_path: String,
        layout_dir: PathBuf,
        radius: u32,
    ) -> Self {
        let silvermere = silvermere
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let claims = build::claims(&project, &silvermere);
        let world = Arc::new(World::new(atlas.clone(), &project, &claims));
        Viewer {
            atlas,
            world,
            project,
            silvermere,
            report: None,
            edit: edit::EditState::default(),
            edits: 0,
            db_path,
            layout_dir,
            layouts: HashMap::new(),
            center: SILVERMERE_BANK,
            radius,
            rebuild: Some(Rebuild::Recenter),
            shown: Vec::new(),
            shown_at: HashMap::new(),
            links: Vec::new(),
            selected: None,
            hovered: None,
            labels: Labels::default(),
            isolate_level: false,
            jump_text: String::new(),
            search_text: String::new(),
            results: Vec::new(),
            status: None,
        }
    }

    pub fn layout(&self, map: u32) -> Option<&MapLayout> {
        self.layouts.get(&map)
    }

    /// The cell of a room on the centre's map, if it has one.
    pub fn cell(&self, k: Key) -> Option<IVec3> {
        self.layouts.get(&k.map)?.pos.get(&k.room).copied()
    }

    pub fn world_pos(&self, k: Key) -> Option<Vec3> {
        self.cell(k).map(cell_pos)
    }

    pub fn is_shown(&self, k: Key) -> bool {
        self.shown_at.contains_key(&k)
    }

    /// The level the selection is on, for isolating it.
    pub fn selected_level(&self) -> Option<i32> {
        match self.selected? {
            Sel::Room(k) | Sel::Away(k, _) => self.cell(k).map(|c| c.y),
            Sel::Link(i) => self.cell(self.links.get(i)?.a).map(|c| c.y),
        }
    }

    /// Lays the project over the stock world again after an edit. `map` when the map's
    /// drawing changes too (an exit, a position, a kind), not just the panels.
    pub fn changed(&mut self, map: bool) {
        let claims = build::claims(&self.project, &self.silvermere);
        self.world = Arc::new(World::new(self.atlas.clone(), &self.project, &claims));
        self.edits += 1;
        if map && self.rebuild.is_none() {
            self.rebuild = Some(Rebuild::Redraw);
        }
    }

    /// Walks from `k`: it becomes the centre, and is selected.
    pub fn go(&mut self, k: Key) {
        let k = self.world.resolve(k);
        if self.world.room(k).is_none() {
            self.status = Some(format!("no room {k} in this database"));
            return;
        }
        self.center = k;
        self.selected = Some(Sel::Room(k));
        self.jump_text = if project::is_ours(k) {
            self.world.short(k)
        } else {
            k.to_string()
        };
        self.rebuild = Some(Rebuild::Recenter);
    }

    /// Selects `k`, walking from it when it isn't on screen.
    pub fn select(&mut self, k: Key, orbit: &mut Orbit) {
        let k = self.world.resolve(k);
        if self.is_shown(k) {
            self.selected = Some(Sel::Room(k));
            if let Some(p) = self.world_pos(k) {
                orbit.target = p;
            }
        } else {
            self.go(k);
        }
    }
}

#[derive(Resource)]
pub struct Orbit {
    pub focus: Vec3,
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Orbit {
            focus: Vec3::ZERO,
            target: Vec3::ZERO,
            yaw: 0.6,
            pitch: 0.75,
            dist: 40.0,
        }
    }
}

#[derive(Component)]
pub struct MapCamera;

// ---------------------------------------------------------------------------------------
// Setup, camera, keys

fn setup(mut commands: Commands, mut egui_settings: ResMut<EguiGlobalSettings>) {
    // egui draws through a camera of its own, so the map camera's viewport can be the space
    // between the panels
    egui_settings.auto_create_primary_context = false;
    commands.spawn((
        MapCamera,
        Camera3d::default(),
        MeshPickingCamera,
        Transform::from_xyz(20.0, 20.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        PrimaryEguiContext,
        Camera2d,
        RenderLayers::none(),
        Camera {
            order: 1,
            output_mode: CameraOutputMode::Write {
                blend_state: Some(BlendState::ALPHA_BLENDING),
                clear_color: ClearColorConfig::None,
            },
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 6000.0,
            ..default()
        },
        Transform::from_xyz(8.0, 20.0, 12.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// The camera follows the mouse only over the map: the wheel zooms when the pointer is over
/// the map (over a panel it scrolls the panel), and a drag orbits or pans when it started
/// over the map, wherever it goes after.
fn orbit_input(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut orbit: ResMut<Orbit>,
    cam: Single<(&Transform, &Camera), With<MapCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut dragging: Local<bool>,
) {
    let (cam, camera) = *cam;
    let over_map = match (window.cursor_position(), camera.logical_viewport_rect()) {
        (Some(p), Some(rect)) => rect.contains(p),
        _ => false,
    };
    let drag_buttons = [MouseButton::Right, MouseButton::Middle];
    if buttons.any_just_pressed(drag_buttons) {
        *dragging = over_map;
    }
    if !buttons.any_pressed(drag_buttons) {
        *dragging = false;
    }
    let d = motion.delta;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let pan =
        buttons.pressed(MouseButton::Middle) || (shift && buttons.pressed(MouseButton::Right));
    if !*dragging {
        // no drag of the map's own
    } else if pan {
        let by = (-cam.right() * d.x + cam.up() * d.y) * orbit.dist * 0.0015;
        orbit.target += by;
        orbit.focus += by;
    } else if buttons.pressed(MouseButton::Right) {
        orbit.yaw -= d.x * 0.005;
        orbit.pitch = (orbit.pitch + d.y * 0.005).clamp(-1.5, 1.5);
    }
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if lines != 0.0 && over_map {
        orbit.dist = (orbit.dist * (1.0 - lines * 0.1)).clamp(3.0, 600.0);
    }
}

fn apply_orbit(
    time: Res<Time>,
    mut orbit: ResMut<Orbit>,
    mut cam: Single<&mut Transform, With<MapCamera>>,
) {
    let t = (time.delta_secs() * 8.0).min(1.0);
    orbit.focus = orbit.focus.lerp(orbit.target, t);
    let dir = Vec3::new(
        orbit.pitch.cos() * orbit.yaw.sin(),
        orbit.pitch.sin(),
        orbit.pitch.cos() * orbit.yaw.cos(),
    );
    **cam = Transform::from_translation(orbit.focus + dir * orbit.dist)
        .looking_at(orbit.focus, Vec3::Y);
}

fn keys(keys: Res<ButtonInput<KeyCode>>, mut v: ResMut<Viewer>, mut orbit: ResMut<Orbit>) {
    let sel = match v.selected {
        Some(Sel::Room(k)) | Some(Sel::Away(k, _)) => Some(k),
        _ => None,
    };
    if keys.just_pressed(KeyCode::KeyF) {
        let p = match v.selected {
            Some(Sel::Room(k)) | Some(Sel::Away(k, _)) => v.world_pos(k),
            Some(Sel::Link(i)) => v
                .links
                .get(i)
                .and_then(|l| Some((v.world_pos(l.a)? + v.world_pos(l.b)?) / 2.0)),
            None => None,
        };
        if let Some(p) = p {
            orbit.target = p;
        }
    }
    let Some(k) = sel else { return };
    if keys.just_pressed(KeyCode::Enter) {
        v.go(k);
        return;
    }
    // moving a stock room by hand pins it; a project room's position is its own
    let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
    let step = if alt && keys.just_pressed(KeyCode::ArrowUp) {
        IVec3::new(0, 0, -1)
    } else if alt && keys.just_pressed(KeyCode::ArrowDown) {
        IVec3::new(0, 0, 1)
    } else if alt && keys.just_pressed(KeyCode::ArrowLeft) {
        IVec3::new(-1, 0, 0)
    } else if alt && keys.just_pressed(KeyCode::ArrowRight) {
        IVec3::new(1, 0, 0)
    } else if keys.just_pressed(KeyCode::PageUp) {
        IVec3::new(0, 1, 0)
    } else if keys.just_pressed(KeyCode::PageDown) {
        IVec3::new(0, -1, 0)
    } else {
        return;
    };
    let Some(cell) = v.cell(k) else { return };
    if project::is_ours(k) {
        if let Some(r) = v.project.room_mut(k) {
            r.at = (cell + step).to_array();
        }
        v.changed(true);
    } else if let Some(l) = v.layouts.get_mut(&k.map) {
        l.move_to(k.room, cell + step);
        v.rebuild = Some(Rebuild::Redraw);
    }
    orbit.target = cell_pos(cell + step);
}

/// Saves every layout that changed.
fn save_layouts(mut v: ResMut<Viewer>) {
    let dir = v.layout_dir.clone();
    let mut failed = None;
    for (map, l) in v.layouts.iter_mut().filter(|(_, l)| l.dirty) {
        match cache::save(&dir, *map, l) {
            Ok(()) => l.dirty = false,
            Err(e) => {
                failed = Some(e);
                l.dirty = false;
            }
        }
    }
    if let Some(e) = failed {
        v.status = Some(format!("couldn't save the layout: {e}"));
    }
}

/// Saves the project a second after its last change, and at once on Ctrl+S.
fn autosave(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut v: ResMut<Viewer>,
    mut seen: Local<u64>,
    mut changed_at: Local<f64>,
) {
    let now = time.elapsed_secs_f64();
    if v.edits != *seen {
        *seen = v.edits;
        *changed_at = now;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let at_once = ctrl && keys.just_pressed(KeyCode::KeyS);
    if v.project.dirty()
        && (at_once || now - *changed_at > 1.0)
        && let Err(e) = v.project.save()
    {
        v.status = Some(format!("couldn't save the project: {e}"));
    }
}
