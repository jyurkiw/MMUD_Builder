# MMUD_Builder

A world editor for [silvermere](https://github.com/jyurkiw/silvermere), a Rust recreation of
MajorMUD 1.11p. It shows rooms and exits on a 3D map, and will edit the fork's own world
content in a builder format compiled into silvermere's content overlay.

**Status: the map viewer, with new rooms.** It reads every room of a silvermere database
and opens on the Bank of Godfrey (1/297), Silvermere's bank. From there it lays out the
rooms within a few exits:

- rooms are cubes coloured by room type, darker when the room is dark; the project's own
  rooms glow a little;
- exits are pipes coloured by exit kind, thinner when one-way;
- an exit to another map is a white stub and ball, labelled with where it goes; double-click
  it to go there;
- faint balls mark where the walk goes on; double-click one to step there;
- up and down are real height.

You can dig new rooms from any room, edit them, give them stock monsters, and compile and
install them into a silvermere checkout. Stock rooms stay read-only for now.

Clicking a room or an exit shows its data. The design, with what comes next, is
[`design/world-editor.md`](https://github.com/jyurkiw/silvermere/blob/design/world-editor/design/world-editor.md)
in silvermere.

## Running

Point it at a **copy** of a silvermere database. It opens the database read-only, but a
copy avoids touching a running server's file.

```
cargo run -- --db path/to/copy-of-silvermere.db
```

| Option | Default | Meaning |
|---|---|---|
| `--db` | (required) | The database to read |
| `--start` | `1/297` | The room to open on, as `map/room`, the way the game's `/room` prints it |
| `--radius` | `4` | How many exits to walk from the centre room |
| `--project` | `.` | The project folder: `areas/` (the rooms you make), `layout/` (saved layouts), `build/` (the compiled file) |
| `--silvermere` | (none) | The silvermere checkout **Install** writes into; it can also be typed in the top bar |

The first build compiles Bevy and takes a few minutes.

## Using it

| Input | Does |
|---|---|
| Left-click | Selects a room or an exit |
| Double-click a room, Enter, or **Walk from here** | Walks from the room: it becomes the centre (double-click a map ball to go to the other map) |
| Right-drag | Orbits |
| Middle-drag, or Shift + right-drag | Pans |
| Wheel | Zooms |
| F | Frames the selection |
| Alt + arrows, Page Up / Page Down | Moves the selected room one cell (north, south, west, east, up, down) and pins it |

- **Top bar:**
  - **Room** jumps to a room: `1/297`, or just `297` on the current map;
  - **Bank** goes back to 1/297;
  - **Walk** sets how many steps to walk;
  - **Re-lay out map** forgets the map's positions, except pinned rooms, and lays it out again;
  - **Labels** shows room numbers, names or nothing;
  - **Isolate** fades every level but the selection's.
- **Left panel:** search every map by room name or `map/room`, and see the rooms on screen. Picking a room that isn't on screen walks there.
- **Right panel:** the selected room's description, type, light, shop, NPC, exits (with their kind and parameters), the exits that lead into it, and its script. Every room in it is a link.

## Making rooms

- **Dig.** Select any room, then press a direction under **Dig a new room**. The new room is
  joined both ways and copies the room's title and look. A direction that already has an
  exit is greyed out.
- **The room form.** Selecting one of your rooms shows its form:
  - its **name** (what exits and the compiler call it, unique);
  - its **title**;
  - the stock room it **copies** (light, flags, its monster group and levels);
  - its **kind** and its **description** (7 lines of 70 characters, checked as you type).
- **Monsters**, from the stock monsters:
  - an **NPC** always in the room;
  - **random monsters**, up to a number, from a monster **group** and its **levels**, or
    **only** one monster. The form lists the monsters these settings can make.
- **Exits.** The form lists the project's exits at a room, with one-way and remove. **Add**
  joins it to another room by name or by number (`1/2140`). Stock rooms get the same list,
  so a stock room can lead into yours.
- **Moving.** Alt + arrows and Page Up / Page Down move one of your rooms. Its position is
  saved with it.
- **Saving.** The project saves itself a second after each change, or at once with Ctrl+S.
  Rooms live in `areas/*.toml` in silvermere-world's builder format: named, not numbered.

### Compile and Install

- **Compile** saves the project and compiles it with silvermere's `silvermere-world` into
  `build/builder.toml`, in the format silvermere's content loader reads, with its claims in
  `build/builder.claims.toml`.
  - Each room gets a number from 9000 up on its map, free in the database you opened and in
    the checkout's hand-written `content/world.toml`.
  - A room keeps its number from one compile to the next.
  - Problems (a bad `like`, a long line, an exit a stock room already has) are listed, and
    nothing is written.
- **Install** compiles, then copies both files into the checkout's `content/`. silvermere
  builds its content into the program and installs it at every start, so rebuild silvermere
  and restart the server to load the rooms.
  - It refuses a checkout that doesn't read `builder.toml` yet (that needs silvermere's
    `feature/world-compiler` branch).

Numbers are given against the database copy you opened. If the server's database has
changed since you copied it, copy it again before you install.

## Layouts

Stock rooms have no positions, so the viewer lays them out from their exits. Each room goes
one cell from the room it was reached from, in the exit's direction. Where MajorMUD's
geometry doesn't close, a room goes in the nearest free cell, and its exit is drawn yellow
as a **misfit**.

A room keeps its cell once placed. Positions are saved per map in `layout/map-<n>.toml`, so
a map looks the same next time. A room moved by hand is **pinned**, and re-laying out the
map leaves it where it is.

## License

MIT; see [LICENSE](LICENSE).
