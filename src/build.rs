//! Compile and Install: the project compiled by silvermere-world into `build/builder.toml`
//! and its claims, and those copied into a silvermere checkout's `content/`.
//!
//! Numbers are allocated against the database the editor opened, plus the checkout's own
//! hand-written `content/world.toml` (which installs beside the compiled file, and may not be
//! in that database yet). silvermere builds its content into the program, so an installed
//! file takes effect when silvermere is rebuilt and restarted.

use std::path::{Path, PathBuf};

use silvermere_world::model::Claims;
use silvermere_world::{Compiled, Used, compile};

use crate::Viewer;
use crate::data::Atlas;
use crate::project::{Project, read_claims};

/// A compile's or install's outcome, for the report window.
pub struct Report {
    pub title: String,
    pub ok: bool,
    pub lines: Vec<String>,
}

fn checkout(silvermere: &str) -> Option<PathBuf> {
    let s = silvermere.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// The claims numbers are kept from: the last compile's, else what the checkout has
/// installed.
pub fn claims(project: &Project, silvermere: &str) -> Claims {
    read_claims(&project.build_dir().join("builder.claims.toml"))
        .or_else(|| {
            checkout(silvermere).and_then(|d| read_claims(&d.join("content/builder.claims.toml")))
        })
        .unwrap_or_default()
}

fn used(atlas: &Atlas, silvermere: &str) -> Result<Used, String> {
    let mut u = Used::default();
    for (k, r) in &atlas.rooms {
        u.rooms.insert((k.map, k.room));
        for e in &r.exits {
            u.exits.insert(
                ((k.map, k.room), e.dir.code()),
                (e.target.map, e.target.room),
            );
        }
    }
    if let Some(dir) = checkout(silvermere) {
        let world = dir.join("content/world.toml");
        if world.exists() {
            let text =
                std::fs::read_to_string(&world).map_err(|e| format!("{}: {e}", world.display()))?;
            u.add_world_toml(&text)
                .map_err(|e| format!("{}: {e}", world.display()))?;
        }
    }
    Ok(u)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn fail(v: &mut Viewer, title: &str, lines: Vec<String>) {
    v.report = Some(Report {
        title: title.into(),
        ok: false,
        lines,
    });
}

/// Saves and compiles the project into `build/`. `None` (with the report up) when it
/// doesn't compile.
pub fn compile_project(v: &mut Viewer) -> Option<Compiled> {
    if let Err(e) = v.project.save() {
        fail(
            v,
            "Compile",
            vec![format!("couldn't save the project: {e}")],
        );
        return None;
    }
    let used = match used(&v.atlas, &v.silvermere) {
        Ok(u) => u,
        Err(e) => {
            fail(v, "Compile", vec![e]);
            return None;
        }
    };
    let previous = claims(&v.project, &v.silvermere);
    let areas: Vec<_> = v.project.areas().cloned().collect();
    let compiled = match compile(&areas, &used, &previous) {
        Ok(c) => c,
        Err(p) => {
            let mut lines = vec![format!("{} problems; nothing was written:", p.0.len())];
            lines.extend(p.0);
            fail(v, "Compile", lines);
            return None;
        }
    };
    let dir = v.project.build_dir();
    let claims_text = match compiled.claims.to_toml() {
        Ok(t) => t,
        Err(e) => {
            fail(v, "Compile", vec![e.to_string()]);
            return None;
        }
    };
    if let Err(e) = write(&dir.join("builder.toml"), &compiled.world)
        .and_then(|()| write(&dir.join("builder.claims.toml"), &claims_text))
    {
        fail(v, "Compile", vec![e]);
        return None;
    }
    v.changed(true);
    Some(compiled)
}

pub fn compile_button(v: &mut Viewer) {
    let Some(c) = compile_project(v) else { return };
    let mut lines = vec![format!(
        "{} rooms compiled into {}",
        c.claims.rooms.len(),
        v.project.build_dir().join("builder.toml").display()
    )];
    lines.extend(c.notes);
    lines.push(format!(
        "Numbers were given against {}{}.",
        v.db_path,
        if checkout(&v.silvermere).is_some() {
            " and the checkout's content/world.toml"
        } else {
            ""
        }
    ));
    v.report = Some(Report {
        title: "Compile".into(),
        ok: true,
        lines,
    });
}

/// Compiles, then copies the compiled file and its claims into the checkout's `content/`.
pub fn install_button(v: &mut Viewer) {
    let Some(dir) = checkout(&v.silvermere) else {
        fail(
            v,
            "Install",
            vec!["Type the silvermere checkout to install into, in the top bar.".into()],
        );
        return;
    };
    let content = dir.join("content");
    let loader = dir.join("crates/silvermere-content/src/lib.rs");
    if !content.is_dir() {
        fail(
            v,
            "Install",
            vec![format!(
                "{} has no content/ folder: is it a silvermere checkout?",
                dir.display()
            )],
        );
        return;
    }
    let reads_it = std::fs::read_to_string(&loader).is_ok_and(|t| t.contains("builder.toml"));
    if !reads_it {
        fail(
            v,
            "Install",
            vec![
                format!("This silvermere ({}) doesn't read builder.toml yet.", dir.display()),
                "It needs the world compiler's change to silvermere-content (branch feature/world-compiler); installing here would stop it building.".into(),
            ],
        );
        return;
    }
    let Some(c) = compile_project(v) else { return };
    let build = v.project.build_dir();
    for f in ["builder.toml", "builder.claims.toml"] {
        if let Err(e) = std::fs::copy(build.join(f), content.join(f)) {
            fail(
                v,
                "Install",
                vec![format!("{}: {e}", content.join(f).display())],
            );
            return;
        }
    }
    let mut lines = vec![
        format!("{} rooms installed into {}", c.claims.rooms.len(), content.display()),
        "silvermere builds its content into the program and installs it at every start: rebuild silvermere and restart the server to load them.".into(),
    ];
    lines.extend(c.notes);
    v.report = Some(Report {
        title: "Install".into(),
        ok: true,
        lines,
    });
}
