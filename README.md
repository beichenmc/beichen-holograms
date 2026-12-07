# beichen-holograms

Independent Rust/WASM Display-entity hologram plugin for BeichenMC with `/holo` (`/hd`, `/hologram`) commands, MiniMessage formatting, dynamic placeholders, and multi-page support.

Target runtime: **BeichenMC `v0.2.0-mc26.3`** (`beichenmc:plugin@0.14.0` WIT / `wasm32-wasip2`).

## Features

- **Native Display entities**: spawns `minecraft:text_display` and `minecraft:item_display` (`#ICON:<item>` or `item:<item>`) via `entity.spawn-display` and updates in-place with diffed `entity.set-display`.
- **Full visual customization**: billboard modes (`center`, `fixed`, `vertical`, `horizontal`), ARGB background color or `transparent`/`default`, text shadow, see-through, scale, line spacing, and view range.
- **Dynamic placeholders**: `{online}`, `{max_players}`, `{tps}`, `{world}` refreshed on a 1-second timer **only** when at least one hologram uses dynamic placeholders (zero timer overhead otherwise, and unchanged lines send zero packets).
- **Multi-page holograms**: add, remove, cycle (`next`/`prev`), or jump (`set`) between pages.
- **Zero-orphan lifecycle**: cleanly despawns all managed entities on `on-disable`, `delete`, and `reload`, and respawns per-world on `world-load`.

## Commands & Permissions

| Command | Permission | Description |
|---|---|---|
| `/holo create <name> [text...]` | `holograms.admin` | Create a hologram at your position |
| `/holo delete <name>` | `holograms.admin` | Delete a hologram |
| `/holo list` / `/holo info <name>` | `holograms.list` / `holograms.info` | List or inspect holograms |
| `/holo movehere <name>` / `/holo teleport <name>` | `holograms.admin` | Move or teleport to a hologram |
| `/holo addline\|setline\|insertline\|removeline ...` | `holograms.admin` | Edit hologram lines |
| `/holo billboard\|scale\|background\|shadow\|seethrough\|spacing\|viewrange ...` | `holograms.admin` | Customize appearance |
| `/holo page <name> <add\|remove\|next\|prev\|set> [idx]` | `holograms.admin` | Manage hologram pages |
| `/holo reload` | `holograms.admin` | Reload `holograms.yml` |

## Build & Test

```bash
rustup target add wasm32-wasip2
cargo build --release -p holograms --target wasm32-wasip2
```

Output component: `target/wasm32-wasip2/release/holograms.wasm` (deploy alongside `holograms/plugin.toml` renamed to `holograms.toml`).

### Host unit tests (`holograms-core`)

```bash
cargo test --target x86_64-pc-windows-gnu -p holograms-core
```

## Interoperability Notice

This is an independent Rust implementation built for BeichenMC. No upstream source code is copied or bundled. Not affiliated with or endorsed by DecentHolograms, FancyHolograms, or their authors.

## License

MIT License (see `LICENSE`).
