//! MMUD_Builder: a 3D map of rooms read from a silvermere database, with the
//! clicked room's data in a side panel. Read-only; a test of the rendering pipeline only.
//!
//! cargo run -- --db <copy of silvermere.db> [--start 1/2140] [--depth 6]
//!
//! Right-drag orbits, middle-drag (or shift + right-drag) pans, the wheel zooms, left-click
//! selects a room or an exit, F frames the selection.

mod data;
mod layout;

use std::collections::{BTreeMap, HashMap};

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraOutputMode, Viewport};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::prelude::*;
use bevy::prelude::*;
use bevy::render::render_resource::BlendState;
use bevy::window::PrimaryWindow;
use bevy_egui::input::{egui_wants_any_keyboard_input, egui_wants_any_pointer_input};
use bevy_egui::{
    EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext,
    egui,
};
use silvermere_types::enums::{Direction, ExitType, RoomType};

use data::{ExitRow, Key, Room, World};

/// World units between two grid cells, across and up.
const CELL: f32 = 3.0;
const LEVEL: f32 = 3.0;

fn main() {
    let mut db_path = None;
    let mut start = "1/2140".to_string();
    let mut depth = 6u32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--db" => db_path = args.next(),
            "--start" => start = args.next().unwrap_or(start),
            "--depth" => depth = args.next().and_then(|d| d.parse().ok()).unwrap_or(depth),
            other => {
                eprintln!("unknown argument `{other}`");
                std::process::exit(2);
            }
        }
    }
    let Some(db_path) = db_path else {
        eprintln!(
            "usage: world-editor-proto --db <copy of silvermere.db> [--start 1/2140] [--depth 6]"
        );
        std::process::exit(2);
    };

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
        .insert_resource(Proto {
            db_path,
            start_text: start,
            depth,
            reload: true,
            ..default()
        })
        .insert_resource(Orbit::default())
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "silvermere world editor - prototype".into(),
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
                rebuild,
                orbit_input.run_if(not(egui_wants_any_pointer_input)),
                keys.run_if(not(egui_wants_any_keyboard_input)),
                apply_orbit,
                style_rooms,
            )
                .chain(),
        )
        .add_systems(EguiPrimaryContextPass, ui)
        .run();
}

// ---------------------------------------------------------------------------------------
// State

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sel {
    Room(Key),
    Link(usize),
}

/// A pair of rooms joined by one or two exits, drawn as one pipe.
#[derive(Debug, Clone)]
struct Link {
    a: Key,
    b: Key,
    /// The exits between them, either way: (from, exit).
    exits: Vec<(Key, ExitRow)>,
    fits: bool,
}

impl Link {
    fn two_way(&self) -> bool {
        self.exits.iter().any(|(f, _)| *f == self.a) && self.exits.iter().any(|(f, _)| *f == self.b)
    }

    /// The exit kind the pipe is coloured by: the first one that isn't plain.
    fn kind(&self) -> ExitType {
        self.exits
            .iter()
            .map(|(_, e)| e.kind)
            .find(|k| *k != ExitType::Normal)
            .unwrap_or(ExitType::Normal)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Labels {
    None,
    #[default]
    Numbers,
    Names,
}

#[derive(Resource, Default)]
struct Proto {
    db_path: String,
    start_text: String,
    depth: u32,
    reload: bool,
    error: Option<String>,
    world: Option<World>,
    pos: HashMap<Key, IVec3>,
    links: Vec<Link>,
    selected: Option<Sel>,
    hovered: Option<Sel>,
    labels: Labels,
    isolate_level: bool,
    filter: String,
}

impl Proto {
    fn room(&self, k: Key) -> Option<&Room> {
        self.world.as_ref()?.rooms.get(&k)
    }

    fn world_pos(&self, k: Key) -> Option<Vec3> {
        self.pos.get(&k).map(|c| cell_pos(*c))
    }

    /// The level the selection is on, for isolating it.
    fn selected_level(&self) -> Option<i32> {
        match self.selected? {
            Sel::Room(k) => self.pos.get(&k).map(|c| c.y),
            Sel::Link(i) => self.pos.get(&self.links.get(i)?.a).map(|c| c.y),
        }
    }
}

fn cell_pos(c: IVec3) -> Vec3 {
    Vec3::new(c.x as f32 * CELL, c.y as f32 * LEVEL, c.z as f32 * CELL)
}

#[derive(Resource)]
struct Orbit {
    focus: Vec3,
    target: Vec3,
    yaw: f32,
    pitch: f32,
    dist: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Orbit {
            focus: Vec3::ZERO,
            target: Vec3::ZERO,
            yaw: 0.6,
            pitch: 0.75,
            dist: 30.0,
        }
    }
}

#[derive(Component)]
struct SceneItem;

#[derive(Component)]
struct RoomCell(Key);

#[derive(Component)]
struct LinkPipe(usize);

/// A mesh's own material and its colour at rest.
#[derive(Component)]
struct Look {
    mat: Handle<StandardMaterial>,
    base: Color,
}

#[derive(Component)]
struct MapCamera;

// ---------------------------------------------------------------------------------------
// Setup and scene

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

fn room_color(r: &Room) -> Color {
    if r.frontier {
        return Color::srgb(0.35, 0.36, 0.40);
    }
    let base = match r.room_type {
        RoomType::Normal => Color::srgb(0.45, 0.62, 0.85),
        RoomType::Shop => Color::srgb(0.95, 0.75, 0.25),
        RoomType::Arena | RoomType::Colliseum => Color::srgb(0.90, 0.30, 0.25),
        RoomType::Lair => Color::srgb(0.65, 0.30, 0.75),
        RoomType::Hotel => Color::srgb(0.40, 0.80, 0.55),
        RoomType::Jail => Color::srgb(0.55, 0.55, 0.55),
        _ => Color::srgb(0.30, 0.80, 0.80),
    };
    if r.light < 0 {
        // a dark room: the same hue, much darker
        base.darker(0.25)
    } else {
        base
    }
}

fn kind_color(k: ExitType, fits: bool) -> Color {
    match k {
        ExitType::Normal if fits => Color::srgb(0.80, 0.82, 0.86),
        ExitType::Normal => Color::srgb(0.95, 0.90, 0.30),
        ExitType::Key | ExitType::Door | ExitType::Gate => Color::srgb(0.95, 0.55, 0.20),
        ExitType::Hidden => Color::srgb(0.50, 0.50, 0.95),
        ExitType::Text | ExitType::Action | ExitType::RemoteAction => {
            Color::srgb(0.30, 0.90, 0.60)
        }
        ExitType::Class | ExitType::Race | ExitType::Level | ExitType::Alignment => {
            Color::srgb(0.95, 0.35, 0.65)
        }
        ExitType::BlockGuard => Color::srgb(0.90, 0.25, 0.25),
        ExitType::MapChange => Color::srgb(1.0, 1.0, 1.0),
        _ => Color::srgb(0.70, 0.45, 0.95),
    }
}

fn links_of(world: &World, pos: &HashMap<Key, IVec3>) -> Vec<Link> {
    let mut by_pair: BTreeMap<(Key, Key), Link> = BTreeMap::new();
    for key in &world.order {
        let room = &world.rooms[key];
        for e in &room.exits {
            if !world.rooms.contains_key(&e.target) || e.target == *key {
                continue;
            }
            let (a, b) = if *key < e.target {
                (*key, e.target)
            } else {
                (e.target, *key)
            };
            let fits = layout::fits(pos, *key, e.dir, e.target);
            let link = by_pair.entry((a, b)).or_insert(Link {
                a,
                b,
                exits: Vec::new(),
                fits: true,
            });
            link.fits &= fits;
            link.exits.push((*key, e.clone()));
        }
    }
    by_pair.into_values().collect()
}

fn rebuild(
    mut commands: Commands,
    mut st: ResMut<Proto>,
    mut orbit: ResMut<Orbit>,
    old: Query<Entity, With<SceneItem>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !st.reload {
        return;
    }
    st.reload = false;
    for e in &old {
        commands.entity(e).despawn();
    }
    let loaded = Key::parse(&st.start_text)
        .ok_or_else(|| format!("`{}` is not like 1/2140", st.start_text))
        .and_then(|start| {
            let db = data::open(&st.db_path).map_err(|e| format!("{}: {e}", st.db_path))?;
            data::walk(&db, start, st.depth)
        });
    let world = match loaded {
        Ok(w) => w,
        Err(e) => {
            st.error = Some(e);
            return;
        }
    };
    st.error = None;
    let pos = layout::place(&world);
    let links = links_of(&world, &pos);

    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let ball = meshes.add(Sphere::new(0.4));
    for key in &world.order {
        let room = &world.rooms[key];
        let base = room_color(room);
        let mat = materials.add(StandardMaterial {
            base_color: base,
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.7,
            ..default()
        });
        let mesh = if room.frontier {
            ball.clone()
        } else {
            cube.clone()
        };
        commands
            .spawn((
                SceneItem,
                RoomCell(*key),
                Pickable::default(),
                Mesh3d(mesh),
                MeshMaterial3d(mat.clone()),
                Look { mat, base },
                Transform::from_translation(cell_pos(pos[key])),
            ))
            .observe(on_click)
            .observe(on_over)
            .observe(on_out);
    }
    for (i, link) in links.iter().enumerate() {
        let a = cell_pos(pos[&link.a]);
        let b = cell_pos(pos[&link.b]);
        let along = b - a;
        let len = along.length();
        if len < 0.01 {
            continue;
        }
        let radius = if link.two_way() { 0.09 } else { 0.05 };
        let base = kind_color(link.kind(), link.fits);
        let mat = materials.add(StandardMaterial {
            base_color: base,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        commands
            .spawn((
                SceneItem,
                LinkPipe(i),
                Pickable::default(),
                Mesh3d(meshes.add(Cylinder::new(radius, len))),
                MeshMaterial3d(mat.clone()),
                Look { mat, base },
                Transform::from_translation((a + b) / 2.0)
                    .with_rotation(Quat::from_rotation_arc(Vec3::Y, along / len)),
            ))
            .observe(on_click)
            .observe(on_over)
            .observe(on_out);
    }
    orbit.target = Vec3::ZERO;
    st.selected = Some(Sel::Room(world.start));
    st.hovered = None;
    st.world = Some(world);
    st.pos = pos;
    st.links = links;
}

fn sel_of(entity: Entity, rooms: &Query<&RoomCell>, pipes: &Query<&LinkPipe>) -> Option<Sel> {
    if let Ok(r) = rooms.get(entity) {
        return Some(Sel::Room(r.0));
    }
    pipes.get(entity).ok().map(|l| Sel::Link(l.0))
}

fn on_click(
    ev: On<PointerClick>,
    rooms: Query<&RoomCell>,
    pipes: Query<&LinkPipe>,
    mut st: ResMut<Proto>,
    mut orbit: ResMut<Orbit>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    st.selected = sel_of(ev.entity, &rooms, &pipes);
    // a double click frames it
    if ev.count >= 2
        && let Some(Sel::Room(k)) = st.selected
        && let Some(p) = st.world_pos(k)
    {
        orbit.target = p;
    }
}

fn on_over(
    ev: On<PointerOver>,
    rooms: Query<&RoomCell>,
    pipes: Query<&LinkPipe>,
    mut st: ResMut<Proto>,
) {
    st.hovered = sel_of(ev.entity, &rooms, &pipes);
}

fn on_out(
    ev: On<PointerOut>,
    rooms: Query<&RoomCell>,
    pipes: Query<&LinkPipe>,
    mut st: ResMut<Proto>,
) {
    if st.hovered == sel_of(ev.entity, &rooms, &pipes) {
        st.hovered = None;
    }
}

/// Highlights the selection and the hovered thing; fades other levels when isolating one.
fn style_rooms(
    st: Res<Proto>,
    rooms: Query<(&RoomCell, &Look)>,
    pipes: Query<(&LinkPipe, &Look)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let level = if st.isolate_level {
        st.selected_level()
    } else {
        None
    };
    let mut set = |look: &Look, sel: bool, hov: bool, on_level: bool| {
        let alpha = if on_level { 1.0 } else { 0.12 };
        let color = look.base.with_alpha(alpha);
        let emissive = if sel {
            LinearRgba::rgb(0.9, 0.9, 0.9)
        } else if hov {
            LinearRgba::rgb(0.25, 0.25, 0.25)
        } else {
            LinearRgba::BLACK
        };
        if let Some(m) = materials.get(&look.mat)
            && m.base_color == color
            && m.emissive == emissive
        {
            return;
        }
        if let Some(mut m) = materials.get_mut(&look.mat) {
            m.base_color = color;
            m.emissive = emissive;
        }
    };
    for (cell, look) in &rooms {
        let s = Some(Sel::Room(cell.0));
        let on = level.is_none_or(|y| st.pos.get(&cell.0).is_some_and(|c| c.y == y));
        set(look, st.selected == s, st.hovered == s, on);
    }
    for (pipe, look) in &pipes {
        let s = Some(Sel::Link(pipe.0));
        let on = level.is_none_or(|y| {
            st.links.get(pipe.0).is_some_and(|l| {
                [l.a, l.b]
                    .iter()
                    .any(|k| st.pos.get(k).is_some_and(|c| c.y == y))
            })
        });
        set(look, st.selected == s, st.hovered == s, on);
    }
}

// ---------------------------------------------------------------------------------------
// Camera

fn orbit_input(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut orbit: ResMut<Orbit>,
    cam: Single<&Transform, With<MapCamera>>,
) {
    let d = motion.delta;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let pan =
        buttons.pressed(MouseButton::Middle) || (shift && buttons.pressed(MouseButton::Right));
    if pan {
        let right = cam.right();
        let up = cam.up();
        let k = orbit.dist * 0.0015;
        let by = (-right * d.x + up * d.y) * k;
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
    if lines != 0.0 {
        orbit.dist = (orbit.dist * (1.0 - lines * 0.1)).clamp(3.0, 400.0);
    }
}

fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    st: Res<Proto>,
    mut orbit: ResMut<Orbit>,
) {
    if keys.just_pressed(KeyCode::KeyF) {
        let p = match st.selected {
            Some(Sel::Room(k)) => st.world_pos(k),
            Some(Sel::Link(i)) => st
                .links
                .get(i)
                .and_then(|l| Some((st.world_pos(l.a)? + st.world_pos(l.b)?) / 2.0)),
            None => None,
        };
        if let Some(p) = p {
            orbit.target = p;
        }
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

// ---------------------------------------------------------------------------------------
// Panels

fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::North => "north",
        Direction::South => "south",
        Direction::East => "east",
        Direction::West => "west",
        Direction::NorthEast => "northeast",
        Direction::NorthWest => "northwest",
        Direction::SouthEast => "southeast",
        Direction::SouthWest => "southwest",
        Direction::Up => "up",
        Direction::Down => "down",
        Direction::Unknown(_) => "?",
    }
}

fn ui(
    mut contexts: EguiContexts,
    mut st: ResMut<Proto>,
    mut orbit: ResMut<Orbit>,
    mut camera: Single<(&mut Camera, &GlobalTransform), With<MapCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let mut root = egui::Ui::new(
        ctx.clone(),
        "root".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let st = &mut *st;

    let top = egui::Panel::top("top")
        .show(&mut root, |ui| {
            ui.horizontal(|ui| {
                ui.label("Start");
                ui.add(egui::TextEdit::singleline(&mut st.start_text).desired_width(70.0));
                ui.label("Depth");
                ui.add(egui::DragValue::new(&mut st.depth).range(1..=60));
                if ui.button("Load").clicked() {
                    st.reload = true;
                }
                ui.separator();
                ui.label("Labels");
                ui.selectable_value(&mut st.labels, Labels::None, "none");
                ui.selectable_value(&mut st.labels, Labels::Numbers, "numbers");
                ui.selectable_value(&mut st.labels, Labels::Names, "names");
                ui.separator();
                ui.checkbox(&mut st.isolate_level, "Isolate the selection's level");
                ui.separator();
                let hover = match st.hovered {
                    Some(Sel::Room(k)) => st.room(k).map(|r| format!("{k}  {}", r.name)),
                    Some(Sel::Link(i)) => {
                        st.links.get(i).map(|l| format!("exit {} - {}", l.a, l.b))
                    }
                    None => None,
                };
                ui.label(hover.unwrap_or_default());
            });
            if let Some(e) = &st.error {
                ui.colored_label(egui::Color32::LIGHT_RED, e);
            }
        })
        .response
        .rect
        .height();

    let mut goto: Option<Key> = None;

    let left = egui::Panel::left("rooms")
        .resizable(true)
        .default_size(260.0)
        .show(&mut root, |ui| {
            let n = st.world.as_ref().map_or(0, |w| w.order.len());
            ui.heading(format!("Rooms ({n})"));
            ui.add(egui::TextEdit::singleline(&mut st.filter).hint_text("filter"));
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                let Some(w) = &st.world else { return };
                let f = st.filter.to_lowercase();
                for k in &w.order {
                    let r = &w.rooms[k];
                    let text = format!("{k}  {}", r.name);
                    if !f.is_empty() && !text.to_lowercase().contains(&f) {
                        continue;
                    }
                    let text = if r.frontier {
                        egui::RichText::new(text).weak()
                    } else {
                        egui::RichText::new(text)
                    };
                    if ui
                        .selectable_label(st.selected == Some(Sel::Room(*k)), text)
                        .clicked()
                    {
                        goto = Some(*k);
                    }
                }
            });
            ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());
        })
        .response
        .rect
        .width();

    let right = egui::Panel::right("detail")
        .resizable(true)
        .default_size(430.0)
        .show(&mut root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let g = match st.selected {
                    Some(Sel::Room(k)) => room_detail(ui, st, k),
                    Some(Sel::Link(i)) => link_detail(ui, st, i),
                    None => {
                        ui.label("Click a room or an exit.");
                        None
                    }
                };
                goto = goto.or(g);
            });
            ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());
        })
        .response
        .rect
        .width();

    if let Some(k) = goto {
        st.selected = Some(Sel::Room(k));
        if let Some(p) = st.world_pos(k) {
            orbit.target = p;
        }
    }

    legend(&ctx, left, top);

    // the map camera renders between the panels
    let scale = window.scale_factor();
    let pos = UVec2::new((left * scale) as u32, (top * scale) as u32);
    let size = UVec2::new(window.physical_width(), window.physical_height())
        .saturating_sub(pos)
        .saturating_sub(UVec2::new((right * scale) as u32, 0))
        .max(UVec2::ONE);
    let (cam, cam_tf) = &mut *camera;
    cam.viewport = Some(Viewport {
        physical_position: pos,
        physical_size: size,
        ..default()
    });

    // labels over the rooms, clipped to the map
    if st.labels != Labels::None {
        let clip = egui::Rect::from_min_size(
            egui::pos2(left, top),
            egui::vec2(size.x as f32 / scale, size.y as f32 / scale),
        );
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::new("labels"),
            ))
            .with_clip_rect(clip);
        let level = if st.isolate_level {
            st.selected_level()
        } else {
            None
        };
        if let Some(w) = &st.world {
            for k in &w.order {
                let c = st.pos[k];
                if level.is_some_and(|y| y != c.y) {
                    continue;
                }
                let Ok(p) = cam.world_to_viewport(cam_tf, cell_pos(c) + Vec3::Y * 0.75) else {
                    continue;
                };
                let text = match st.labels {
                    Labels::Names => w.rooms[k]
                        .name
                        .trim_start_matches("Newhaven, ")
                        .to_string(),
                    _ => k.room.to_string(),
                };
                painter.text(
                    egui::pos2(p.x, p.y),
                    egui::Align2::CENTER_BOTTOM,
                    text,
                    egui::FontId::proportional(12.0),
                    egui::Color32::from_gray(225),
                );
            }
        }
    }
    Ok(())
}

fn legend(ctx: &egui::Context, left: f32, top: f32) {
    egui::Area::new("legend".into())
        .fixed_pos(egui::pos2(left + 10.0, top + 10.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.small("Right-drag orbit · middle or shift-right-drag pan · wheel zoom · F or double-click frames");
                ui.small("Cubes: blue normal, gold shop, red arena, green hotel; darker = dark room; balls = edge of the walk");
                ui.small("Pipes: grey plain, yellow plain but misfit, orange key/door, blue hidden, green text/action, pink class/race/level, red guard; thin = one-way");
            });
        });
}

fn room_link(ui: &mut egui::Ui, st: &Proto, k: Key) -> bool {
    let name = st
        .room(k)
        .map_or("(not loaded)".to_string(), |r| r.name.clone());
    ui.link(format!("{k} {name}")).clicked()
}

fn room_detail(ui: &mut egui::Ui, st: &Proto, k: Key) -> Option<Key> {
    let Some(r) = st.room(k) else {
        ui.label(format!("{k}: not loaded"));
        return None;
    };
    let mut goto = None;
    ui.heading(&r.name);
    let cell = st.pos.get(&k).copied().unwrap_or_default();
    ui.label(format!(
        "{k}   grid {}, {}, level {}   {} steps from the start{}",
        cell.x,
        cell.z,
        cell.y,
        r.depth,
        if r.frontier {
            " (edge: exits not walked)"
        } else {
            ""
        }
    ));
    ui.separator();
    for line in &r.desc {
        ui.label(line);
    }
    ui.separator();
    egui::Grid::new("fields").num_columns(2).show(ui, |ui| {
        ui.label("Type");
        ui.label(format!("{:?}", r.room_type));
        ui.end_row();
        ui.label("Light");
        ui.label(format!(
            "{}{}",
            r.light,
            if r.light < 0 { " (dark)" } else { "" }
        ));
        ui.end_row();
        ui.label("Max monsters");
        ui.label(r.max_monsters.to_string());
        ui.end_row();
        ui.label("Shop");
        ui.label(
            r.shop
                .as_ref()
                .map_or("-".into(), |(n, s)| format!("{n} {s}")),
        );
        ui.end_row();
        ui.label("NPC");
        ui.label(
            r.specmon
                .as_ref()
                .map_or("-".into(), |(n, s)| format!("{n} {s}")),
        );
        ui.end_row();
    });
    ui.separator();
    ui.strong("Exits");
    egui::Grid::new("exits")
        .num_columns(4)
        .striped(true)
        .show(ui, |ui| {
            for e in &r.exits {
                ui.label(dir_name(e.dir));
                if room_link(ui, st, e.target) {
                    goto = Some(e.target);
                }
                ui.label(format!("{:?}", e.kind));
                let fits = layout::fits(&st.pos, k, e.dir, e.target);
                ui.label(format!(
                    "{}{}",
                    if e.par == [0; 4] {
                        String::new()
                    } else {
                        format!("{:?}", e.par)
                    },
                    if fits || st.room(e.target).is_none() {
                        ""
                    } else {
                        "  misfit"
                    }
                ));
                ui.end_row();
            }
        });
    if let Some((n, text)) = &r.script {
        ui.separator();
        ui.strong(format!("Script (text {n})"));
        ui.add(
            egui::TextEdit::multiline(&mut text.as_str())
                .code_editor()
                .desired_width(f32::INFINITY),
        );
    }
    goto
}

fn link_detail(ui: &mut egui::Ui, st: &Proto, i: usize) -> Option<Key> {
    let l = st.links.get(i)?;
    let mut goto = None;
    ui.heading(if l.two_way() {
        "Two-way exit"
    } else {
        "One-way exit"
    });
    if !l.fits {
        ui.colored_label(
            egui::Color32::YELLOW,
            "Misfit: the rooms don't sit where the direction says (the layout couldn't put them there).",
        );
    }
    ui.separator();
    for (from, e) in &l.exits {
        ui.horizontal(|ui| {
            if room_link(ui, st, *from) {
                goto = Some(*from);
            }
            ui.label(format!("- {} ->", dir_name(e.dir)));
            if room_link(ui, st, e.target) {
                goto = Some(e.target);
            }
        });
        ui.label(format!("    {:?}   par {:?}", e.kind, e.par));
    }
    goto
}
