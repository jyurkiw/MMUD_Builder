# MMUD_Builder

A world editor for [silvermere](https://github.com/jyurkiw/silvermere), a Rust recreation of
MajorMUD 1.11p. It shows rooms and exits on a 3D map, and will edit the fork's own world
content in a builder format compiled into silvermere's content overlay.

**Status: prototype.** For now it is a read-only viewer. It walks the exits from a room in a
silvermere database and draws them in 3D:

- rooms are cubes coloured by room type, darker when the room is dark;
- exits are pipes coloured by exit kind, thinner when one-way;
- up and down are real height.

Clicking a room or an exit shows its data. The design, with what comes next, is
[`design/world-editor.md`](https://github.com/jyurkiw/silvermere/blob/design/world-editor/design/world-editor.md)
in silvermere.

## Running

Point it at a **copy** of a silvermere database. It opens the database read-only, but a
copy avoids touching a running server's file.

```
cargo run -- --db path/to/copy-of-silvermere.db --start 1/2140 --depth 6
```

- `--start`: the room to walk from, as `map/room` (Newhaven's Village Entrance by default).
- `--depth`: how many exits to follow from it.

The first build compiles Bevy and takes a few minutes.

## Controls

| Input | Does |
|---|---|
| Left-click | Selects a room or an exit |
| Right-drag | Orbits |
| Middle-drag, or Shift + right-drag | Pans |
| Wheel | Zooms |
| F, or double-click | Frames the selection |

The top bar sets the start room and depth, the labels (room numbers or names) and whether to
isolate the selected room's level. The left panel lists the rooms walked; the right panel
shows the selection.

## License

MIT; see [LICENSE](LICENSE).
