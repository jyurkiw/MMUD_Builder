# MMUD_Builder

A world editor for [silvermere](https://github.com/jyurkiw/silvermere), a Rust recreation of
MajorMUD 1.11p. It shows rooms and exits on a 3D map, and will edit the fork's own world
content in a builder format compiled into silvermere's content overlay.

**Status: the map viewer.** It's read-only for now. It reads every room of a silvermere
database and opens on the Bank of Godfrey (1/297), Silvermere's bank. From there it lays
out the rooms within a few exits:

- rooms are cubes coloured by room type, darker when the room is dark;
- exits are pipes coloured by exit kind, thinner when one-way;
- an exit to another map is a white stub;
- up and down are real height.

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
| `--radius` | `8` | How many exits to walk from the centre room |
| `--project` | `.` | The folder whose `layout/` holds the saved layouts |

The first build compiles Bevy and takes a few minutes.

## Using it

| Input | Does |
|---|---|
| Left-click | Selects a room or an exit |
| Double-click a room, Enter, or **Walk from here** | Walks from the room: it becomes the centre |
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
