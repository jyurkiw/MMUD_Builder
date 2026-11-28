//! The editing panels: digging a new room from any room, the project room's form (name,
//! title, description, kind, its monsters), and the exits the project adds.

use bevy_egui::egui;
use silvermere_types::enums::{Direction, RoomType};
use silvermere_types::names::MONSTER_TYPES;
use silvermere_types::sizes::NROOMMONS;
use silvermere_world::compile::{
    DESC_LINE_MAX, DESC_LINES, TITLE_MAX, desc_lines, dir_name, direction,
};
use silvermere_world::model::Room;

use crate::data::{Atlas, Key};
use crate::layout::offset;
use crate::project::is_ours;
use crate::{Sel, Viewer};

/// The directions in the order the forms list them.
pub const DIRS: [Direction; 10] = [
    Direction::North,
    Direction::NorthEast,
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
    Direction::Up,
    Direction::Down,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Npc,
    Spawn,
}

/// The forms' own state: text being typed that isn't the room's until it's committed.
#[derive(Default)]
pub struct EditState {
    /// The room the buffers below were filled from.
    pub for_key: Option<Key>,
    pub name: String,
    pub like: String,
    pub exit_dir: usize,
    pub exit_to: String,
    pub exit_one_way: bool,
    /// The monster field whose picker is open.
    pub picking: Option<Pick>,
    pub query: String,
}

/// What a panel asked the map for.
#[derive(Default)]
pub struct Asked {
    pub select: Option<Key>,
}

fn short(d: Direction) -> &'static str {
    match d {
        Direction::North => "N",
        Direction::South => "S",
        Direction::East => "E",
        Direction::West => "W",
        Direction::NorthEast => "NE",
        Direction::NorthWest => "NW",
        Direction::SouthEast => "SE",
        Direction::SouthWest => "SW",
        Direction::Up => "Up",
        Direction::Down => "Down",
        Direction::Unknown(_) => "?",
    }
}

/// Buttons that dig a new room each way from `k`, joined to it both ways.
pub fn dig_panel(ui: &mut egui::Ui, v: &mut Viewer, k: Key) {
    let Some(room) = v.world.room(k) else { return };
    let taken: Vec<Direction> = room.exits.iter().map(|e| e.dir).collect();
    ui.strong("Dig a new room");
    ui.small("A new room that way, joined both ways, copying this room's title and look.");
    use Direction::*;
    let rows = [
        [Some(NorthWest), Some(North), Some(NorthEast), Some(Up)],
        [Some(West), None, Some(East), None],
        [Some(SouthWest), Some(South), Some(SouthEast), Some(Down)],
    ];
    let mut dig_to = None;
    egui::Grid::new("dig").spacing([4.0, 4.0]).show(ui, |ui| {
        for row in rows {
            for d in row {
                match d {
                    Some(d) => {
                        let free = !taken.contains(&d);
                        let b = ui
                            .add_enabled(
                                free,
                                egui::Button::new(short(d)).min_size(egui::vec2(44.0, 0.0)),
                            )
                            .on_disabled_hover_text(format!(
                                "{} already has an exit {}",
                                v.world.key_text(k),
                                dir_name(d)
                            ));
                        if b.clicked() {
                            dig_to = Some(d);
                        }
                    }
                    None => {
                        ui.label("");
                    }
                }
            }
            ui.end_row();
        }
    });
    if let Some(d) = dig_to {
        dig(v, k, d);
    }
}

fn dig(v: &mut Viewer, k: Key, d: Direction) {
    let Some(cell) = v.cell(k) else {
        v.status = Some("walk to the room first: it has no place on the map yet".into());
        return;
    };
    let want = cell + offset(d);
    let cell = match v.layout(k.map) {
        Some(l) if l.at(want).is_some() => l.nearest_free(want),
        _ => want,
    };
    let like = if is_ours(k) {
        v.project
            .room(k)
            .and_then(|r| Key::parse(&r.like, k.map))
            .unwrap_or(k)
    } else {
        k
    };
    let title = v
        .world
        .room(k)
        .map_or("New room".to_string(), |r| r.name.clone());
    let new = v.project.dig(k, dir_name(d), cell.to_array(), like, &title);
    // a room dug from a shop, a bank or an arena is a plain room until it's told otherwise
    let like_kind = v.atlas.room(like).map(|r| r.room_type);
    if like_kind.is_some_and(|t| t != RoomType::Normal)
        && let Some(r) = v.project.room_mut(new)
    {
        r.kind = Some("Normal".into());
    }
    v.changed(true);
    v.selected = Some(Sel::Room(new));
    v.edit.for_key = None;
}

fn refill(v: &mut Viewer, k: Key) {
    if v.edit.for_key == Some(k) {
        return;
    }
    let r = v.project.room(k).cloned().unwrap_or_default();
    v.edit = EditState {
        for_key: Some(k),
        name: r.name,
        like: r.like,
        ..Default::default()
    };
}

/// The form of a project room.
pub fn project_room(ui: &mut egui::Ui, v: &mut Viewer, k: Key, asked: &mut Asked) {
    refill(v, k);
    let world = v.world.clone();
    let atlas = v.atlas.clone();
    let Some(orig) = v.project.room(k).cloned() else {
        ui.label("no such room");
        return;
    };
    let shown = world.room(k).cloned();
    let mut r = orig.clone();

    ui.heading(&r.title);
    ui.label(format!(
        "{}   ·   grid {}, {}, level {}   ·   the editor's room",
        world.key_text(k),
        r.at[0],
        r.at[2],
        r.at[1]
    ));
    let mut delete = false;
    ui.horizontal(|ui| {
        if ui.button("Walk from here").clicked() {
            asked.select = Some(k);
            v.go(k);
        }
        if ui
            .button("Delete room")
            .on_hover_text("Deletes the room and every exit to or from it")
            .clicked()
        {
            delete = true;
        }
    });
    if delete {
        v.project.delete(k);
        if let Some(l) = v.layouts.get_mut(&k.map) {
            l.forget(k.room);
        }
        v.selected = None;
        v.edit.for_key = None;
        v.changed(true);
        return;
    }
    ui.separator();

    let mut rename = None;
    let mut map_changed = false;
    egui::Grid::new("form").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Name");
        let resp = ui.add(egui::TextEdit::singleline(&mut v.edit.name).desired_width(220.0));
        if resp.lost_focus() && v.edit.name != r.name {
            rename = Some(v.edit.name.clone());
        }
        ui.end_row();

        ui.label("Title");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut r.title).desired_width(300.0));
            let n = r.title.chars().count();
            let text = egui::RichText::new(format!("{n}/{TITLE_MAX}")).small();
            ui.label(if n > TITLE_MAX { text.color(egui::Color32::LIGHT_RED) } else { text.weak() });
        });
        ui.end_row();

        ui.label("Copies");
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut v.edit.like)
                    .desired_width(80.0)
                    .hint_text("1/2140"),
            );
            if resp.lost_focus() && v.edit.like != r.like {
                match Key::parse(&v.edit.like, k.map) {
                    Some(l) if atlas.room(l).is_some() => {
                        r.like = l.to_string();
                        v.edit.like = r.like.clone();
                        map_changed = true;
                    }
                    _ => {
                        v.status = Some(format!("`{}` isn't a stock room", v.edit.like));
                        v.edit.like = r.like.clone();
                    }
                }
            }
            if let Some(l) = Key::parse(&r.like, k.map)
                && ui.link(atlas.label(l)).clicked()
            {
                asked.select = Some(l);
            }
        })
        .response
        .on_hover_text("The stock room it copies what it doesn't say: light, flags, its monster group and levels unless set below");
        ui.end_row();

        ui.label("Kind");
        let like_kind = Key::parse(&r.like, k.map)
            .and_then(|l| atlas.room(l))
            .map_or(RoomType::Normal, |l| l.room_type);
        let text = r.kind.clone().unwrap_or_else(|| format!("as copied ({like_kind:?})"));
        egui::ComboBox::from_id_salt("kind").selected_text(text).show_ui(ui, |ui| {
            if ui.selectable_label(r.kind.is_none(), format!("as copied ({like_kind:?})")).clicked() {
                r.kind = None;
                map_changed = true;
            }
            for t in RoomType::ALL {
                let name = format!("{t:?}");
                if ui.selectable_label(r.kind.as_deref() == Some(name.as_str()), &name).clicked() {
                    r.kind = Some(name);
                    map_changed = true;
                }
            }
        });
        ui.end_row();
    });

    ui.separator();
    ui.strong("Description");
    ui.add(
        egui::TextEdit::multiline(&mut r.desc)
            .font(egui::TextStyle::Monospace)
            .desired_rows(7)
            .desired_width(f32::INFINITY)
            .hint_text("Up to 7 lines of up to 70 characters"),
    );
    let lines = desc_lines(&r.desc);
    let long = lines
        .iter()
        .filter(|l| l.chars().count() > DESC_LINE_MAX)
        .count();
    let mut note = format!("{} of {DESC_LINES} lines", lines.len());
    if long > 0 {
        note.push_str(&format!(", {long} longer than {DESC_LINE_MAX} characters"));
    }
    let note = egui::RichText::new(note).small();
    ui.label(if lines.len() > DESC_LINES || long > 0 {
        note.color(egui::Color32::LIGHT_RED)
    } else {
        note.weak()
    });

    ui.separator();
    monsters(ui, v, &atlas, &mut r, shown.as_ref());

    if r != orig {
        let at_moved = r.at != orig.at;
        if let Some(room) = v.project.room_mut(k) {
            *room = r;
        }
        v.changed(map_changed || at_moved);
    }
    if let Some(to) = rename {
        match v.project.rename(k, &to) {
            Ok(()) => v.changed(false),
            Err(e) => {
                v.status = Some(e);
                v.edit.name = v
                    .project
                    .room(k)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
            }
        }
    }

    ui.separator();
    exits_panel(ui, v, k, asked);
    ui.separator();
    dig_panel(ui, v, k);
}

/// The room's NPC and random monsters, with the monsters its settings can make.
fn monsters(
    ui: &mut egui::Ui,
    v: &mut Viewer,
    atlas: &Atlas,
    r: &mut Room,
    shown: Option<&crate::data::Room>,
) {
    ui.strong("Monsters");
    egui::Grid::new("monsters")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("NPC")
                .on_hover_text("A stock monster always in the room");
            monster_field(ui, v, atlas, Pick::Npc, &mut r.npc);
            ui.end_row();

            ui.label("Random monsters");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut r.max_monsters).range(0..=NROOMMONS as u8));
                ui.label("at most");
            });
            ui.end_row();

            let group = shown.map_or(0, |s| s.mon_group);
            ui.label("Group")
                .on_hover_text("The monster group they come from; the copied room's unless set");
            let name = |g: i64| {
                usize::try_from(g)
                    .ok()
                    .and_then(|g| MONSTER_TYPES.get(g))
                    .map_or(format!("{g}"), |n| format!("{n} ({g})"))
            };
            let text = match r.mon_group {
                Some(g) => name(i64::from(g)),
                None => format!("as copied: {}", name(group)),
            };
            egui::ComboBox::from_id_salt("group")
                .selected_text(text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(r.mon_group.is_none(), "as copied")
                        .clicked()
                    {
                        r.mon_group = None;
                    }
                    for (i, _) in MONSTER_TYPES.iter().enumerate() {
                        let g = i as i16;
                        if ui
                            .selectable_label(r.mon_group == Some(g), name(i64::from(g)))
                            .clicked()
                        {
                            r.mon_group = Some(g);
                        }
                    }
                });
            ui.end_row();

            ui.label("Levels").on_hover_text(
                "The generation levels (genindex) of the group's monsters it makes; 0 is no limit",
            );
            ui.horizontal(|ui| {
                let mut lo = r
                    .min_level
                    .unwrap_or(shown.map_or(0, |s| s.min_level) as i16);
                let mut hi = r
                    .max_level
                    .unwrap_or(shown.map_or(0, |s| s.max_level) as i16);
                if ui
                    .add(egui::DragValue::new(&mut lo).range(0..=999))
                    .changed()
                {
                    r.min_level = Some(lo);
                }
                ui.label("to");
                if ui
                    .add(egui::DragValue::new(&mut hi).range(0..=999))
                    .changed()
                {
                    r.max_level = Some(hi);
                }
                if (r.min_level.is_some() || r.max_level.is_some())
                    && ui.small_button("as copied").clicked()
                {
                    r.min_level = None;
                    r.max_level = None;
                }
            });
            ui.end_row();

            ui.label("Only")
                .on_hover_text("One stock monster it makes instead of the group's");
            monster_field(ui, v, atlas, Pick::Spawn, &mut r.gen_monster);
            ui.end_row();
        });

    // what it can make
    let group = r
        .mon_group
        .map(i64::from)
        .or(shown.map(|s| s.mon_group))
        .unwrap_or(0);
    let lo = r
        .min_level
        .map(i64::from)
        .or(shown.map(|s| s.min_level))
        .unwrap_or(0);
    let hi = r
        .max_level
        .map(i64::from)
        .or(shown.map(|s| s.max_level))
        .unwrap_or(0);
    if r.max_monsters == 0 {
        ui.small("No random monsters (at most 0).");
    } else if let Some(m) = r.gen_monster {
        ui.small(format!(
            "Makes only {m} {}.",
            atlas.monster_name(i64::from(m))
        ));
    } else if hi == 0 {
        ui.colored_label(
            egui::Color32::LIGHT_RED,
            "A max level of 0 makes none of the group's monsters: the game needs a max level to pick from the group.",
        );
    } else {
        let pool: Vec<String> = atlas
            .monsters
            .iter()
            .filter(|(_, m)| {
                m.montype == group && (lo == 0 || m.genindex >= lo) && m.genindex <= hi
            })
            .map(|(n, m)| format!("{n} {}", m.name))
            .collect();
        if pool.is_empty() {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "No monster of that group is in those levels.",
            );
        } else {
            ui.small(format!(
                "Can make {} monsters: {}",
                pool.len(),
                pool.iter().take(24).cloned().collect::<Vec<_>>().join(", ")
            ))
            .on_hover_text(pool.join("\n"));
        }
    }
}

/// A stock monster by number, with a search to pick one.
fn monster_field(
    ui: &mut egui::Ui,
    v: &mut Viewer,
    atlas: &Atlas,
    which: Pick,
    value: &mut Option<i32>,
) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            match value {
                Some(n) => ui.label(format!("{n} {}", atlas.monster_name(i64::from(*n)))),
                None => ui.weak("none"),
            };
            let open = v.edit.picking == Some(which);
            if ui
                .small_button(if open { "close" } else { "choose" })
                .clicked()
            {
                v.edit.picking = if open { None } else { Some(which) };
                v.edit.query.clear();
            }
            if value.is_some() && ui.small_button("clear").clicked() {
                *value = None;
            }
        });
        if v.edit.picking != Some(which) {
            return;
        }
        ui.add(
            egui::TextEdit::singleline(&mut v.edit.query)
                .hint_text("a monster's name or number")
                .desired_width(260.0),
        );
        let q = v.edit.query.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt(("pick", which as u8))
            .max_height(180.0)
            .show(ui, |ui| {
                for (n, m) in atlas
                    .monsters
                    .iter()
                    .filter(|(n, m)| {
                        q.is_empty() || n.to_string() == q || m.name.to_lowercase().contains(&q)
                    })
                    .take(60)
                {
                    let group = usize::try_from(m.montype)
                        .ok()
                        .and_then(|g| MONSTER_TYPES.get(g))
                        .copied()
                        .unwrap_or("?");
                    if ui
                        .selectable_label(
                            false,
                            format!("{n} {}   ({group}, level {})", m.name, m.level),
                        )
                        .clicked()
                    {
                        *value = i32::try_from(*n).ok();
                        v.edit.picking = None;
                    }
                }
            });
    });
}

/// The project's exits at room `k` (a project room or a stock one), with a form to add one.
pub fn exits_panel(ui: &mut egui::Ui, v: &mut Viewer, k: Key, asked: &mut Asked) {
    refill(v, k);
    let world = v.world.clone();
    let mut rows = Vec::new();
    for (ai, i, x) in v.project.exits() {
        let map = v.project.areas[ai].area.area.map;
        let (Some(from), Some(to), Some(d)) = (
            v.project.end_key(&x.from, map),
            v.project.end_key(&x.to, map),
            direction(&x.dir),
        ) else {
            continue;
        };
        if from == k {
            let how = if x.one_way {
                "one way out"
            } else {
                "both ways"
            };
            rows.push((ai, i, dir_name(d), to, how, x.one_way));
        } else if to == k {
            let back = d.reverse().map_or("?", dir_name);
            let how = if x.one_way { "one way in" } else { "both ways" };
            rows.push((ai, i, back, from, how, x.one_way));
        }
    }
    ui.strong("The editor's exits");
    let mut remove = None;
    let mut toggle = None;
    if rows.is_empty() {
        ui.weak("none");
    }
    egui::Grid::new("pexits")
        .num_columns(4)
        .striped(true)
        .show(ui, |ui| {
            for (ai, i, d, other, how, one_way) in &rows {
                ui.label(*d);
                if ui.link(world.label(*other)).clicked() {
                    asked.select = Some(*other);
                }
                let mut ow = *one_way;
                let label = if *one_way { *how } else { "one way" };
                if ui
                    .checkbox(&mut ow, label)
                    .on_hover_text("One way: only from the exit's first room; otherwise both ways")
                    .changed()
                {
                    toggle = Some((*ai, *i, ow));
                }
                if ui.small_button("remove").clicked() {
                    remove = Some((*ai, *i));
                }
                ui.end_row();
            }
        });
    if let Some((ai, i, ow)) = toggle
        && let Some(x) = v.project.exit_mut(ai, i)
    {
        x.one_way = ow;
        v.changed(true);
    }
    if let Some((ai, i)) = remove {
        v.project.remove_exit(ai, i);
        v.changed(true);
    }

    ui.horizontal(|ui| {
        ui.label("Add");
        egui::ComboBox::from_id_salt("exit-dir")
            .width(90.0)
            .selected_text(dir_name(DIRS[v.edit.exit_dir]))
            .show_ui(ui, |ui| {
                for (i, d) in DIRS.iter().enumerate() {
                    ui.selectable_value(&mut v.edit.exit_dir, i, dir_name(*d));
                }
            });
        ui.label("to");
        ui.add(
            egui::TextEdit::singleline(&mut v.edit.exit_to)
                .desired_width(110.0)
                .hint_text("a name or 1/2140"),
        );
        ui.checkbox(&mut v.edit.exit_one_way, "one way");
        if ui.button("Add").clicked() {
            add_exit(v, k);
        }
    });
}

fn add_exit(v: &mut Viewer, k: Key) {
    let s = v.edit.exit_to.trim().to_string();
    let to = if s.contains('/') || s.chars().all(|c| c.is_ascii_digit()) {
        Key::parse(&s, k.map).map(|t| v.world.resolve(t))
    } else {
        v.project.key(&s)
    };
    let Some(to) = to.filter(|t| v.world.contains(*t)) else {
        v.status = Some(format!("no room `{s}`"));
        return;
    };
    let d = DIRS[v.edit.exit_dir];
    if v.world
        .room(k)
        .is_some_and(|r| r.exits.iter().any(|e| e.dir == d))
    {
        v.status = Some(format!(
            "{} already has an exit {}",
            v.world.key_text(k),
            dir_name(d)
        ));
        return;
    }
    match v.project.add_exit(k, dir_name(d), to, v.edit.exit_one_way) {
        Ok(()) => {
            v.edit.exit_to.clear();
            v.changed(true);
        }
        Err(e) => v.status = Some(e),
    }
}
