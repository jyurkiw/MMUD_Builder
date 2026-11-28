//! The panels around the map: the top bar (jump, walk radius, labels), search and the rooms
//! on screen on the left, the selection on the right; and the room labels over the map.

use bevy::camera::Viewport;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::{EguiContexts, egui};
use silvermere_types::enums::Direction;

use crate::data::Key;
use crate::project::is_ours;
use crate::{
    Labels, MapCamera, Orbit, Rebuild, SILVERMERE_BANK, Sel, Viewer, build, cell_pos, edit, layout,
};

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

/// What a panel asked for this frame.
#[derive(Default)]
struct Ask {
    select: Option<Key>,
    go: Option<Key>,
    relayout: bool,
    toggle_pin: Option<Key>,
    compile: bool,
    install: bool,
}

pub fn ui(
    mut contexts: EguiContexts,
    mut v: ResMut<Viewer>,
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
    let v = &mut *v;
    let mut ask = Ask::default();

    let top = egui::Panel::top("top")
        .show(&mut root, |ui| top_bar(ui, v, &mut ask))
        .response
        .rect
        .height();
    let bottom = egui::Panel::bottom("status")
        .show(&mut root, |ui| {
            ui.horizontal(|ui| {
                ui.small(format!(
                    "{}   ·   {} rooms on {} maps   ·   map {}: {} rooms, {} on screen",
                    v.db_path,
                    v.world.room_count(),
                    v.world.map_count(),
                    v.center.map,
                    v.world.map_len(v.center.map),
                    v.shown.len(),
                ));
                ui.separator();
                let rooms: usize = v.project.areas().map(|a| a.room.len()).sum();
                ui.small(format!(
                    "project {}: {rooms} rooms in {} areas, {}",
                    v.project.dir.display(),
                    v.project.areas.len(),
                    if v.project.dirty() {
                        "saving..."
                    } else {
                        "saved"
                    }
                ));
                if let Some(s) = &v.status {
                    ui.separator();
                    ui.colored_label(egui::Color32::LIGHT_RED, s);
                }
            });
        })
        .response
        .rect
        .height();
    let left = egui::Panel::left("rooms")
        .resizable(true)
        .default_size(280.0)
        .show(&mut root, |ui| left_panel(ui, v, &mut ask))
        .response
        .rect
        .width();
    let right = egui::Panel::right("detail")
        .resizable(true)
        .default_size(440.0)
        .show(&mut root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match v.selected {
                Some(Sel::Room(k)) if is_ours(k) => {
                    let mut asked = edit::Asked::default();
                    edit::project_room(ui, v, k, &mut asked);
                    ask.select = ask.select.or(asked.select);
                }
                Some(Sel::Room(k)) => {
                    room_detail(ui, v, k, &mut ask);
                    if v.world.room(k).is_some() {
                        ui.separator();
                        let mut asked = edit::Asked::default();
                        edit::exits_panel(ui, v, k, &mut asked);
                        ask.select = ask.select.or(asked.select);
                        ui.separator();
                        edit::dig_panel(ui, v, k);
                    }
                }
                Some(Sel::Link(i)) => link_detail(ui, v, i, &mut ask),
                Some(Sel::Away(k, i)) => away_detail(ui, v, k, i, &mut ask),
                None => {
                    ui.label("Click a room or an exit.");
                }
            });
            ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());
        })
        .response
        .rect
        .width();

    if let Some(k) = ask.go {
        v.go(k);
    } else if let Some(k) = ask.select {
        v.select(k, &mut orbit);
    }
    if ask.compile {
        build::compile_button(v);
    }
    if ask.install {
        build::install_button(v);
    }
    report(&ctx, v);
    if ask.relayout {
        if let Some(l) = v.layouts.get_mut(&v.center.map) {
            l.clear_unpinned();
        }
        v.rebuild = Some(Rebuild::Recenter);
    }
    if let Some(k) = ask.toggle_pin
        && let Some(l) = v.layouts.get_mut(&k.map)
    {
        if !l.pinned.remove(&k.room) {
            l.pinned.insert(k.room);
        }
        l.dirty = true;
    }

    legend(&ctx, left, top);

    // the map camera renders between the panels
    let scale = window.scale_factor();
    let pos = UVec2::new((left * scale) as u32, (top * scale) as u32);
    let size = UVec2::new(window.physical_width(), window.physical_height())
        .saturating_sub(pos)
        .saturating_sub(UVec2::new((right * scale) as u32, (bottom * scale) as u32))
        .max(UVec2::ONE);
    let (cam, cam_tf) = &mut *camera;
    cam.viewport = Some(Viewport {
        physical_position: pos,
        physical_size: size,
        ..default()
    });

    if v.labels != Labels::None {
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
        let level = if v.isolate_level {
            v.selected_level()
        } else {
            None
        };
        for s in &v.shown {
            let Some(c) = v.cell(s.key) else { continue };
            if level.is_some_and(|y| y != c.y) {
                continue;
            }
            // exits to other maps say where they go
            if !s.edge
                && let Some(room) = v.world.room(s.key)
            {
                for e in room.exits.iter().filter(|e| e.target.map != s.key.map) {
                    let dir = layout::offset(e.dir).as_vec3();
                    let dir = if dir == Vec3::ZERO {
                        Vec3::Y
                    } else {
                        dir.normalize()
                    };
                    let at = cell_pos(c) + dir * 1.5 + Vec3::Y * 0.45;
                    let Ok(p) = cam.world_to_viewport(cam_tf, at) else {
                        continue;
                    };
                    painter.text(
                        egui::pos2(p.x, p.y),
                        egui::Align2::CENTER_BOTTOM,
                        format!("to map {} ({})", e.target.map, e.target),
                        egui::FontId::proportional(12.0),
                        egui::Color32::WHITE,
                    );
                }
            }
            // the walk's edge is a marker, not a room to read
            if s.edge {
                continue;
            }
            let Ok(p) = cam.world_to_viewport(cam_tf, cell_pos(c) + Vec3::Y * 0.75) else {
                continue;
            };
            let text = match v.labels {
                Labels::Names => v
                    .world
                    .room(s.key)
                    .map_or(String::new(), |r| r.name.clone()),
                _ => v.world.short(s.key),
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
    Ok(())
}

fn top_bar(ui: &mut egui::Ui, v: &mut Viewer, ask: &mut Ask) {
    ui.horizontal(|ui| {
        ui.label("Room");
        let r = ui.add(
            egui::TextEdit::singleline(&mut v.jump_text)
                .desired_width(80.0)
                .hint_text("1/297"),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Go").clicked() || enter {
            match Key::parse(&v.jump_text, v.center.map) {
                Some(k) => ask.go = Some(k),
                None => v.status = Some(format!("`{}` isn't a room like 1/297", v.jump_text)),
            }
        }
        if ui.button("Bank").on_hover_text("The Bank of Godfrey, 1/297").clicked() {
            ask.go = Some(SILVERMERE_BANK);
        }
        ui.separator();
        ui.label("Walk");
        if ui
            .add(egui::DragValue::new(&mut v.radius).range(1..=40).suffix(" steps"))
            .changed()
        {
            v.rebuild = Some(Rebuild::Redraw);
        }
        if ui
            .button("Re-lay out map")
            .on_hover_text("Forget this map's positions, except pinned rooms, and lay it out again from the centre")
            .clicked()
        {
            ask.relayout = true;
        }
        ui.separator();
        ui.label("Labels");
        ui.selectable_value(&mut v.labels, Labels::None, "none");
        ui.selectable_value(&mut v.labels, Labels::Numbers, "numbers");
        ui.selectable_value(&mut v.labels, Labels::Names, "names");
        ui.separator();
        ui.checkbox(&mut v.isolate_level, "Isolate the selection's level");
        ui.separator();
        let hover = match v.hovered {
            Some(Sel::Room(k)) => Some(v.world.label(k)),
            Some(Sel::Link(i)) => v.links.get(i).map(|l| format!("exit {} - {}", l.a, l.b)),
            Some(Sel::Away(k, i)) => v
                .world
                .room(k)
                .and_then(|r| r.exits.get(i))
                .map(|e| format!("{k} {} to map {}", dir_name(e.dir), e.target.map)),
            None => None,
        };
        ui.label(hover.unwrap_or_default());
    });
    ui.horizontal(|ui| {
        if ui
            .button("Compile")
            .on_hover_text("Saves and compiles the project into build/builder.toml, numbering its rooms against this database")
            .clicked()
        {
            ask.compile = true;
        }
        if ui
            .button("Install")
            .on_hover_text("Compiles, then copies builder.toml and its claims into the silvermere checkout's content/")
            .clicked()
        {
            ask.install = true;
        }
        ui.label("into silvermere");
        ui.add(
            egui::TextEdit::singleline(&mut v.silvermere)
                .desired_width(260.0)
                .hint_text("a silvermere checkout, E:/Repos/silvermere-world"),
        );
    });
}

/// The last compile's or install's outcome.
fn report(ctx: &egui::Context, v: &mut Viewer) {
    let Some(r) = &v.report else { return };
    let mut open = true;
    egui::Window::new(r.title.as_str())
        .open(&mut open)
        .collapsible(false)
        .default_width(560.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            if !r.ok {
                ui.colored_label(egui::Color32::LIGHT_RED, "Not done.");
            }
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    for l in &r.lines {
                        ui.label(l);
                    }
                });
        });
    if !open {
        v.report = None;
    }
}

fn left_panel(ui: &mut egui::Ui, v: &mut Viewer, ask: &mut Ask) {
    ui.heading("Search");
    let r = ui.add(
        egui::TextEdit::singleline(&mut v.search_text)
            .hint_text("a room's name, or 1/297")
            .desired_width(f32::INFINITY),
    );
    if r.changed() {
        v.results = v.world.search(&v.search_text, 300);
    }
    if !v.search_text.trim().is_empty() {
        ui.small(match v.results.len() {
            300 => "300 or more rooms; showing the first 300".to_string(),
            n => format!("{n} rooms"),
        });
        egui::ScrollArea::vertical()
            .id_salt("results")
            .max_height(260.0)
            .show(ui, |ui| {
                for k in &v.results {
                    if ui
                        .selectable_label(v.selected == Some(Sel::Room(*k)), v.world.label(*k))
                        .clicked()
                    {
                        ask.select = Some(*k);
                    }
                }
            });
    }
    ui.separator();
    ui.heading(format!("On screen ({})", v.shown.len()));
    ui.small(format!(
        "walking {} steps from {}",
        v.radius,
        v.world.label(v.center)
    ));
    egui::ScrollArea::vertical()
        .id_salt("shown")
        .show(ui, |ui| {
            for s in &v.shown {
                let text = egui::RichText::new(v.world.label(s.key));
                let text = if s.edge { text.weak() } else { text };
                if ui
                    .selectable_label(v.selected == Some(Sel::Room(s.key)), text)
                    .clicked()
                {
                    ask.select = Some(s.key);
                }
            }
        });
    ui.allocate_rect(ui.available_rect_before_wrap(), egui::Sense::hover());
}

fn legend(ctx: &egui::Context, left: f32, top: f32) {
    egui::Area::new("legend".into())
        .fixed_pos(egui::pos2(left + 10.0, top + 10.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.small("Right-drag orbit · middle or shift-right-drag pan · wheel zoom · F frames · Enter or double-click walks from the selection");
                ui.small("Alt + arrows, Page Up / Page Down: move the selected room (pins it)");
                ui.small("Cubes: blue normal, gold shop, red arena, green hotel, purple lair; darker = dark; glowing = the editor's rooms; faint balls = the walk goes on (double-click to step there)");
                ui.small("Pipes: grey plain, yellow misfit, orange key/door, blue hidden/spell, green text/action, pink class/race/level, red guard, white stub and ball = to another map (double-click to go); thin = one-way");
            });
        });
}

/// A link to a room: selects it (walking there if it's off screen).
fn room_link(ui: &mut egui::Ui, v: &Viewer, k: Key, ask: &mut Ask) {
    let text = v.world.label(k);
    let text = if v.is_shown(k) {
        text
    } else {
        format!("{text}  ↗")
    };
    if ui.link(text).clicked() {
        ask.select = Some(k);
    }
}

fn room_detail(ui: &mut egui::Ui, v: &Viewer, k: Key, ask: &mut Ask) {
    let Some(r) = v.world.room(k) else {
        ui.label(format!("{k}: no such room"));
        return;
    };
    ui.heading(&r.name);
    let cell = v.cell(k).unwrap_or_default();
    let pinned = v.layout(k.map).is_some_and(|l| l.pinned.contains(&k.room));
    let depth = v
        .shown_at
        .get(&k)
        .and_then(|i| v.shown.get(*i))
        .map(|s| s.depth);
    ui.label(format!(
        "{k}   ·   grid {}, {}, level {}{}{}",
        cell.x,
        cell.z,
        cell.y,
        if pinned { "   ·   pinned" } else { "" },
        depth.map_or(String::new(), |d| format!(
            "   ·   {d} steps from the centre"
        )),
    ));
    ui.horizontal(|ui| {
        if ui.button("Walk from here").clicked() {
            ask.go = Some(k);
        }
        if ui.button(if pinned { "Unpin" } else { "Pin" }).clicked() {
            ask.toggle_pin = Some(k);
        }
    });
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
        ui.label(if r.shop == 0 {
            "-".into()
        } else {
            format!("{} {}", r.shop, v.world.stock.shop_name(r.shop))
        });
        ui.end_row();
        ui.label("NPC");
        ui.label(if r.specmon == 0 {
            "-".into()
        } else {
            format!("{} {}", r.specmon, v.world.stock.monster_name(r.specmon))
        });
        ui.end_row();
        ui.label("Random monsters");
        ui.label(if r.max_monsters == 0 {
            "none".to_string()
        } else {
            let group = usize::try_from(r.mon_group)
                .ok()
                .and_then(|g| silvermere_types::names::MONSTER_TYPES.get(g))
                .copied()
                .unwrap_or("?");
            format!(
                "at most {}, {group}, levels {} to {}",
                r.max_monsters, r.min_level, r.max_level
            )
        });
        ui.end_row();
    });
    ui.separator();
    ui.strong("Exits");
    let lay = v.layout(k.map);
    egui::Grid::new("exits")
        .num_columns(4)
        .striped(true)
        .show(ui, |ui| {
            for e in &r.exits {
                ui.label(dir_name(e.dir));
                room_link(ui, v, e.target, ask);
                ui.label(format!("{:?}", e.kind));
                let misfit = e.target.map == k.map
                    && v.is_shown(e.target)
                    && lay.is_some_and(|l| !layout::fits(l, k, e.dir, e.target));
                ui.label(format!(
                    "{}{}",
                    if e.par == [0; 4] {
                        String::new()
                    } else {
                        format!("{:?}", e.par)
                    },
                    if misfit { "  misfit" } else { "" }
                ));
                ui.end_row();
            }
        });
    let list = v.world.entrances(k);
    if !list.is_empty() {
        ui.separator();
        ui.strong("Ways in");
        egui::Grid::new("entrances")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for (from, i) in list {
                    let Some(e) = v.world.room(from).and_then(|r| r.exits.get(i)) else {
                        continue;
                    };
                    room_link(ui, v, from, ask);
                    ui.label(dir_name(e.dir));
                    ui.label(format!("{:?}", e.kind));
                    ui.end_row();
                }
            });
    }
    if r.cmdtext != 0 {
        ui.separator();
        ui.strong(format!("Script (text {})", r.cmdtext));
        let text = v.world.stock.script(r.cmdtext);
        ui.add(
            egui::TextEdit::multiline(&mut text.as_str())
                .code_editor()
                .desired_width(f32::INFINITY),
        );
    }
}

fn exit_line(ui: &mut egui::Ui, v: &Viewer, from: Key, i: usize, ask: &mut Ask) {
    let Some(e) = v.world.room(from).and_then(|r| r.exits.get(i)) else {
        return;
    };
    ui.horizontal(|ui| {
        room_link(ui, v, from, ask);
        ui.label(format!("- {} ->", dir_name(e.dir)));
        room_link(ui, v, e.target, ask);
    });
    ui.label(format!("    {:?}   par {:?}", e.kind, e.par));
}

fn link_detail(ui: &mut egui::Ui, v: &Viewer, i: usize, ask: &mut Ask) {
    let Some(l) = v.links.get(i) else { return };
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
    for &(from, i) in &l.exits {
        exit_line(ui, v, from, i, ask);
    }
}

fn away_detail(ui: &mut egui::Ui, v: &Viewer, k: Key, i: usize, ask: &mut Ask) {
    ui.heading("Exit to another map");
    ui.separator();
    exit_line(ui, v, k, i, ask);
    if let Some(e) = v.world.room(k).and_then(|r| r.exits.get(i))
        && ui.button(format!("Walk from {}", e.target)).clicked()
    {
        ask.go = Some(e.target);
    }
}
