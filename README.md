# EveryTux

A fast, native **Linux port of Everything (voidtools)** written in **Rust**.

EveryTux builds an in-memory index of your files and folders so you can search hundreds of thousands of entries in **milliseconds as you type** — with a lightweight `egui` desktop UI and CLI mode in a single native binary.

## Features

- **Instant RAM-Indexed Search**: Sub-millisecond live filtering while typing, with prefix-match ranking.
- **Powerful Query Syntax**:
  - Multi-term matching: `project cargo`
  - Wildcards (`*` and `?`): `*.iso`, `report_202?.pdf`
  - Extension filter: `ext:rs main`
  - Type filter: `dir: downloads`, `file: config`
- **Virtualized 60 FPS Results Table**: Smooth scrolling over thousands of hits without lag.
- **Quick Actions**: Double-click to open (`xdg-open`), open containing folder, or copy full path.
- **CLI Mode Included**:
  - `everytux --search "ext:rs main" --root ~/Projekte`
  - `everytux --stats --root ~`

## Build & Run

```bash
cargo build --release
./target/release/everytux
```

Run tests:

```bash
cargo test
```

## License

MIT — see [LICENSE](LICENSE).
