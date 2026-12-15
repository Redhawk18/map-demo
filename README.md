# AscendingGraphics 0.48.0 — Map Rendering Example

A complete, runnable example of rendering a tile map with
[`ascending_graphics`](https://crates.io/crates/ascending_graphics) **0.48.0**
(wgpu 31 + winit 0.30).

![screenshot](docs/screenshot.png)

The example has no asset files. The tilesheet is generated in memory and then
loaded through the library's normal `Texture` → `TileSheet` → `AtlasSet` path.

## What it demonstrates

| Feature | Where |
|---|---|
| Creating the `wgpu::Instance` and `GpuRenderer` (`InstanceExt::create_device`) | `State::new` |
| Only the map pipeline is enabled (`EnabledPipelines { map_pipeline: true, .. }`) | `State::new` |
| Splitting a tilesheet into an `AtlasSet` (`Texture::new_tilesheet`) | `State::new`, `build_tilesheet` |
| Four `Map`s (2 × 2 grid of 32 × 32 tiles, 32 px tiles) forming one 64 × 64 world | `State::new`, `fill_maps` |
| `MapLayers::Ground` for terrain (grass, flowers, sand, dirt road, cobblestone, water) | `fill_maps` |
| `MapLayers::Mask` for objects (rocks, bushes, tree trunks) | `fill_maps` |
| `MapLayers::Anim1..Anim4` for animated water (frames switch every `anim_time` ms) | `fill_maps` |
| `MapLayers::Fringe` for tree tops that always draw above everything | `fill_maps` |
| Per-frame `MapRenderer::update` / `finalize` and `RenderMap::render_map` for buffer layers 0 (lower) and 1 (upper) | `State::redraw` |
| Orthographic `System<FlatControls>` camera with panning and zooming around the window centre | `reset_camera`, `zoom_by`, `apply_panning` |
| Window resize handling (new projection and depth texture) | `State::redraw` |

## Controls

| Key | Action |
|---|---|
| `W` `A` `S` `D` / arrow keys | Pan |
| Mouse wheel, `+` / `-` | Zoom (0.25× – 4×) |
| `R` | Reset camera |
| `Esc` | Quit |

The window title shows FPS and the current zoom.

## Running

### NixOS / Nix

```sh
nix develop -c cargo run --release
```

The dev shell provides `cargo`/`rustc` and sets `LD_LIBRARY_PATH` for the
libraries wgpu and winit `dlopen` at runtime (Vulkan loader, libGL, Wayland,
xkbcommon, X11).

### Other Linux, macOS, Windows

```sh
cargo run --release
```

Requires Rust ≥ 1.94 (edition 2024). On Linux you need working Vulkan or GL
drivers.

## Gotchas (found while building this)

1. **`ascending_graphics` 0.48.0 doesn't build on stable Rust out of the box.**
   It depends on `ascending_time` 0.5.1 with default features, which pull in
   `bytey_derive` and `mmap_bytey_derive`. Both use
   `#![feature(proc_macro_diagnostic)]`. `.cargo/config.toml` sets
   `RUSTC_BOOTSTRAP=bytey_derive,mmap_bytey_derive`, which enables unstable
   features **only for those two proc-macro crates**. You can delete that file
   if you build with nightly.
2. **On NixOS, use the host's nixpkgs for the dev shell.** When the flake was
   pinned to a different nixpkgs revision, the shell's glibc (2.42) was older
   than the one the system Mesa drivers need (2.44). Vulkan then rejected every
   driver and the library panicked with *"Unable to find compatible
   adapters"*. `flake.nix` uses `inputs.nixpkgs.url = "nixpkgs"` (the flake
   registry, which resolves to the system's nixpkgs) to avoid this.
   `VK_LOADER_DEBUG=error` shows the real cause if it ever comes back.
3. **Map tile ids are atlas indices, not tilesheet slots.** Use
   `tilesheet.tiles[slot].tex_id` for `TileData::id`. Atlas index `0` is the
   reserved empty tile, and `id: 0` means "no tile".
4. **Map Y points up** (the orthographic projection is `bottom: 0, top: height`).
   That's why a tree's top half goes on the tile at `y + 1`.
5. `Map::set_tile` indexes with `size.y` where it means `size.x`, so keep maps
   square (as `Map::new` does).

## Project layout

```
Cargo.toml            ascending_graphics =0.48.0 + pollster
.cargo/config.toml    RUSTC_BOOTSTRAP scoped to the two nightly-only derive crates
flake.nix             Nix dev shell (toolchain + runtime libraries)
src/main.rs           the whole example
docs/screenshot.png   captured from a real run
```

## Build record

| | |
|---|---|
| Model | **Claude Opus 5.5** (`claude-opus-5-5`), running in Claude Code (CLI) |
| Started | 5:30 PM EST, Mon Dec 14 2026 (start time reported by the user) |
| Finished | 5:48 PM EST, Mon Dec 14 2026 |
| Duration | ≈ 18 minutes |
| Tokens | ≈ 52k output tokens. The Claude Code status line showed **51.8k** at 16m 43s (5:46 PM). The final total is slightly higher, and the screen locked before it could be read again. Run `/cost` in that session for exact input and output totals. |
| Verified | Builds with no warnings; `cargo clippy` is clean. Ran on an AMD Radeon RX 7900 XTX (Vulkan/RADV) at about 165 FPS with VSync; the screenshot above comes from that run. Water animation wasn't checked visually because the screen locked before a second capture. |
