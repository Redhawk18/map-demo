//! A complete, self-contained example that renders a tile map with
//! AscendingGraphics 0.48.0.
//!
//! What it shows:
//! - creating the wgpu instance / [`GpuRenderer`] from a winit window
//! - building a tilesheet in memory and splitting it into an [`AtlasSet`]
//! - filling several [`Map`]s (2 x 2 grid of 32 x 32 tiles) using the
//!   Ground, Mask, Anim1-4 (animated water) and Fringe (tree tops) layers
//! - updating/finalizing the [`MapRenderer`] every frame and drawing the
//!   lower and upper map buffer layers in a render pass
//! - an orthographic [`System`] camera with panning and zooming
//!
//! Controls: WASD / arrow keys pan, mouse wheel or +/- zoom,
//! R resets the camera, Esc quits.

use graphics::{
    AdapterOptions, AdapterPowerSettings, AtlasSet, Color, EnabledPipelines, GpuRenderer,
    InstanceExt, Map, MapLayers, MapRenderer, MapZLayers, RenderMap, System, Texture, TileData,
    UVec3, Vec2, Vec3,
    camera::{
        Projection,
        controls::{FlatControls, FlatSettings},
    },
    image::{DynamicImage, Rgba, RgbaImage},
    time::FrameTime,
    wgpu,
    winit::{
        application::ApplicationHandler,
        dpi::PhysicalSize,
        event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent},
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        keyboard::{KeyCode, PhysicalKey},
        window::{Window, WindowId},
    },
};
use std::{collections::HashSet, error::Error, f32::consts::PI, sync::Arc};

/// Pixel size of one tile. The tilesheet and every Map must agree on this.
const TILE_SIZE: u32 = 32;
/// `Map::new` always creates 32 x 32 tile maps.
const MAP_TILES: u32 = 32;
/// How many maps we lay out side by side to form the world.
const MAPS_X: u32 = 2;
const MAPS_Y: u32 = 2;
const WORLD_W: u32 = MAP_TILES * MAPS_X;
const WORLD_H: u32 = MAP_TILES * MAPS_Y;
/// Animation frame time (ms) of the water tiles on the Anim1-4 layers.
const WATER_ANIM_MS: u32 = 300;
const PAN_SPEED: f32 = 700.0;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 4.0;

// -----------------------------------------------------------------------------
// Tilesheet
// -----------------------------------------------------------------------------

/// Slots in our generated tilesheet (row-major, 8 tiles per row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Grass = 0,
    GrassFlowers,
    Sand,
    Dirt,
    Stone,
    Water0,
    Water1,
    Water2,
    Water3,
    TreeTop,
    TreeBottom,
    Rock,
    Bush,
}

const SHEET_COLS: u32 = 8;
const SHEET_ROWS: u32 = 2;

/// Cheap deterministic integer hash, used for all "randomness".
fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x
        .wrapping_mul(0x27d4_eb2d)
        .wrapping_add(y.wrapping_mul(0x1656_67b1))
        .wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

fn rand01(x: u32, y: u32, seed: u32) -> f32 {
    (hash(x, y, seed) & 0xffff) as f32 / 65535.0
}

fn shade(rgb: [u8; 3], delta: f32) -> Rgba<u8> {
    let c = |v: u8| (v as f32 + delta).clamp(0.0, 255.0) as u8;
    Rgba([c(rgb[0]), c(rgb[1]), c(rgb[2]), 255])
}

/// Paints one tile slot of the sheet using a per-pixel closure.
fn paint(sheet: &mut RgbaImage, tile: Tile, f: impl Fn(u32, u32) -> Option<Rgba<u8>>) {
    let slot = tile as u32;
    let (ox, oy) = (
        (slot % SHEET_COLS) * TILE_SIZE,
        (slot / SHEET_COLS) * TILE_SIZE,
    );

    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            if let Some(px) = f(x, y) {
                sheet.put_pixel(ox + x, oy + y, px);
            }
        }
    }
}

fn grass_pixel(x: u32, y: u32, seed: u32) -> Rgba<u8> {
    let n = rand01(x, y, seed);
    let blade = rand01(x, y, seed + 7);

    if blade > 0.94 {
        shade([100, 180, 70], 0.0)
    } else if blade < 0.05 {
        shade([48, 118, 40], 0.0)
    } else {
        shade([72, 150, 56], (n - 0.5) * 24.0)
    }
}

fn water_pixel(x: u32, y: u32, frame: u32) -> Rgba<u8> {
    // Periods of 16/32 px divide the tile size, so the waves tile seamlessly.
    let phase = frame as f32 * PI * 0.5;
    let fx = x as f32 / 16.0;
    let fy = y as f32 / 32.0;
    let w =
        (2.0 * PI * (fx + fy) + phase).sin() * (2.0 * PI * (y as f32 / 16.0) - phase * 0.5).cos();
    let n = (rand01(x, y, 99) - 0.5) * 8.0;

    if w > 0.8 {
        shade([120, 180, 240], n)
    } else if w > 0.5 {
        shade([70, 135, 210], n)
    } else {
        shade([38, 98, 178], n)
    }
}

/// Builds the whole tilesheet in memory so the example needs no asset files.
/// You would normally use `Texture::from_file("tiles.png")` instead.
fn build_tilesheet() -> RgbaImage {
    let mut sheet = RgbaImage::new(SHEET_COLS * TILE_SIZE, SHEET_ROWS * TILE_SIZE);

    paint(&mut sheet, Tile::Grass, |x, y| Some(grass_pixel(x, y, 1)));

    paint(&mut sheet, Tile::GrassFlowers, |x, y| {
        // A few 2x2 flowers on top of grass.
        let (cx, cy) = (x / 2, y / 2);
        let r = rand01(cx, cy, 42);

        Some(if r > 0.965 {
            match hash(cx, cy, 43) % 3 {
                0 => Rgba([240, 230, 90, 255]),
                1 => Rgba([235, 110, 140, 255]),
                _ => Rgba([245, 245, 250, 255]),
            }
        } else {
            grass_pixel(x, y, 1)
        })
    });

    paint(&mut sheet, Tile::Sand, |x, y| {
        Some(if rand01(x, y, 5) > 0.95 {
            shade([188, 165, 112], 0.0)
        } else {
            shade([222, 200, 142], (rand01(x, y, 6) - 0.5) * 18.0)
        })
    });

    paint(&mut sheet, Tile::Dirt, |x, y| {
        Some(if rand01(x / 2, y / 2, 8) > 0.96 {
            shade([125, 120, 110], 0.0)
        } else {
            shade([150, 108, 66], (rand01(x, y, 9) - 0.5) * 22.0)
        })
    });

    paint(&mut sheet, Tile::Stone, |x, y| {
        // Offset-row cobblestones, 16 x 8 px each.
        let row = y / 8;
        let bx = (x + (row % 2) * 8) % 16;
        let by = y % 8;

        Some(if bx == 0 || by == 0 {
            Rgba([88, 88, 94, 255])
        } else {
            let brick = rand01((x + (row % 2) * 8) / 16, row, 11);
            let edge = if bx == 1 || by == 1 { 18.0 } else { 0.0 };
            shade(
                [146, 146, 152],
                (brick - 0.5) * 30.0 + (rand01(x, y, 12) - 0.5) * 10.0 + edge,
            )
        })
    });

    for (frame, tile) in [Tile::Water0, Tile::Water1, Tile::Water2, Tile::Water3]
        .into_iter()
        .enumerate()
    {
        paint(&mut sheet, tile, |x, y| {
            Some(water_pixel(x, y, frame as u32))
        });
    }

    // The tree is 32 x 64 px: its lower half goes on the Mask layer and its
    // upper half on the Fringe layer, so the canopy draws above anything that
    // would stand behind it.
    let tree_pixel = |x: u32, y: u32| -> Option<Rgba<u8>> {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        // canopy
        let (cx, cy, r) = (16.0, 25.0, 15.0);
        let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();

        if d <= r {
            let light = ((fx - (cx - 5.0)).powi(2) + (fy - (cy - 6.0)).powi(2)).sqrt();
            let n = (rand01(x / 2, y / 2, 21) - 0.5) * 26.0;

            return Some(if d > r - 1.5 {
                Rgba([24, 74, 30, 255])
            } else if light < 6.0 {
                shade([88, 170, 70], n)
            } else {
                shade([42, 122, 48], n)
            });
        }

        // trunk
        if (13..19).contains(&x) && (36..58).contains(&y) {
            let stripe = if x.is_multiple_of(3) { -20.0 } else { 0.0 };
            return Some(shade([106, 72, 42], stripe));
        }

        // soft shadow under the tree
        let sd = ((fx - 16.0) / 12.0).powi(2) + ((fy - 58.0) / 4.0).powi(2);

        (sd <= 1.0).then_some(Rgba([0, 0, 0, 80]))
    };

    paint(&mut sheet, Tile::TreeTop, tree_pixel);
    paint(&mut sheet, Tile::TreeBottom, |x, y| {
        tree_pixel(x, y + TILE_SIZE)
    });

    paint(&mut sheet, Tile::Rock, |x, y| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let d = ((fx - 16.0) / 11.0).powi(2) + ((fy - 18.0) / 9.0).powi(2);
        let sd = ((fx - 17.0) / 12.0).powi(2) + ((fy - 26.0) / 4.0).powi(2);

        if d <= 1.0 {
            let lit = fx < 15.0 && fy < 16.0;
            Some(if d > 0.85 {
                Rgba([70, 70, 76, 255])
            } else {
                shade(
                    if lit {
                        [178, 178, 184]
                    } else {
                        [128, 128, 134]
                    },
                    (rand01(x, y, 31) - 0.5) * 14.0,
                )
            })
        } else {
            (sd <= 1.0).then_some(Rgba([0, 0, 0, 70]))
        }
    });

    paint(&mut sheet, Tile::Bush, |x, y| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let blobs = [(11.0, 18.0, 8.0), (21.0, 18.0, 8.0), (16.0, 12.0, 8.0)];
        let inside = blobs
            .iter()
            .map(|(cx, cy, r)| ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() - r)
            .fold(f32::MAX, f32::min);

        if inside <= 0.0 {
            Some(if inside > -1.2 {
                Rgba([26, 80, 30, 255])
            } else if rand01(x / 2, y / 2, 51) > 0.93 {
                Rgba([200, 40, 50, 255])
            } else {
                shade([52, 138, 52], (rand01(x, y, 52) - 0.5) * 24.0)
            })
        } else {
            None
        }
    });

    sheet
}

// -----------------------------------------------------------------------------
// World generation
// -----------------------------------------------------------------------------

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (ix, iy) = (x0 as i32, y0 as i32);
    let r = |dx: i32, dy: i32| rand01((ix + dx) as u32, (iy + dy) as u32, seed);

    lerp(
        lerp(r(0, 0), r(1, 0), s(fx)),
        lerp(r(0, 1), r(1, 1), s(fx)),
        s(fy),
    )
}

fn elevation(x: u32, y: u32) -> f32 {
    let (x, y) = (x as f32, y as f32);

    0.55 * value_noise(x / 14.0, y / 14.0, 1)
        + 0.30 * value_noise(x / 7.0, y / 7.0, 2)
        + 0.15 * value_noise(x / 3.5, y / 3.5, 3)
}

/// What the world looks like, independent of how it is split into Maps.
struct World {
    ground: Vec<Tile>,
    /// Objects on the Mask layer (rocks, bushes, tree trunks).
    mask: Vec<Option<Tile>>,
    /// Objects on the Fringe layer (tree tops) - always drawn above.
    fringe: Vec<Option<Tile>>,
}

impl World {
    fn idx(x: u32, y: u32) -> usize {
        (y * WORLD_W + x) as usize
    }

    fn generate() -> Self {
        let n = (WORLD_W * WORLD_H) as usize;
        let mut world = World {
            ground: vec![Tile::Grass; n],
            mask: vec![None; n],
            fringe: vec![None; n],
        };

        // Terrain from layered value noise.
        for y in 0..WORLD_H {
            for x in 0..WORLD_W {
                let e = elevation(x, y);

                world.ground[Self::idx(x, y)] = if e < 0.40 {
                    Tile::Water0
                } else if e < 0.45 {
                    Tile::Sand
                } else if e > 0.68 {
                    Tile::Stone
                } else if rand01(x, y, 77) > 0.88 {
                    Tile::GrassFlowers
                } else {
                    Tile::Grass
                };
            }
        }

        // A winding dirt road across the land (it stops at water).
        for x in 0..WORLD_W {
            let center = WORLD_H as f32 * 0.5 + (x as f32 / 6.0).sin() * 5.0;

            for y in [center.floor() as u32, center.floor() as u32 + 1] {
                let i = Self::idx(x, y.min(WORLD_H - 1));

                if world.ground[i] != Tile::Water0 {
                    world.ground[i] = Tile::Dirt;
                }
            }
        }

        // Scatter objects. Map Y grows upwards, so a tree's top half lives
        // on the tile at y + 1.
        for y in 0..WORLD_H {
            for x in 0..WORLD_W {
                let i = Self::idx(x, y);
                let ground = world.ground[i];
                let r = rand01(x, y, 1234);
                let grassy = matches!(ground, Tile::Grass | Tile::GrassFlowers);

                if grassy
                    && r < 0.10
                    && y + 1 < WORLD_H
                    && world.mask[i].is_none()
                    && world.fringe[i].is_none()
                    && matches!(
                        world.ground[Self::idx(x, y + 1)],
                        Tile::Grass | Tile::GrassFlowers
                    )
                    && world.mask[Self::idx(x, y + 1)].is_none()
                    && (x == 0 || world.mask[Self::idx(x - 1, y)].is_none())
                {
                    world.mask[i] = Some(Tile::TreeBottom);
                    world.fringe[Self::idx(x, y + 1)] = Some(Tile::TreeTop);
                } else if grassy && r > 0.97 && world.fringe[i].is_none() {
                    world.mask[i] = Some(Tile::Bush);
                } else if matches!(ground, Tile::Stone | Tile::Sand)
                    && r > 0.95
                    && world.fringe[i].is_none()
                {
                    world.mask[i] = Some(Tile::Rock);
                }
            }
        }

        world
    }
}

/// Copies the world into a grid of AscendingGraphics [`Map`]s.
fn fill_maps(maps: &mut [Map], world: &World, tile_ids: &[usize]) {
    let opaque = Color::rgba(255, 255, 255, 255);

    let mut set = |wx: u32, wy: u32, layer: MapLayers, tile: Tile| {
        let (mx, my) = (wx / MAP_TILES, wy / MAP_TILES);
        let map = &mut maps[(my * MAPS_X + mx) as usize];

        map.set_tile(
            UVec3::new(wx % MAP_TILES, wy % MAP_TILES, layer as u32),
            TileData {
                // The id is the AtlasSet index of the tile, not the sheet slot.
                id: tile_ids[tile as usize],
                color: opaque,
                anim_time: WATER_ANIM_MS,
            },
        );
    };

    for wy in 0..WORLD_H {
        for wx in 0..WORLD_W {
            let i = World::idx(wx, wy);
            let ground = world.ground[i];

            set(wx, wy, MapLayers::Ground, ground);

            // Anim1..Anim4 are shown one at a time, cycling every
            // `anim_time` ms, which gives us animated water for free.
            if ground == Tile::Water0 {
                set(wx, wy, MapLayers::Anim1, Tile::Water0);
                set(wx, wy, MapLayers::Anim2, Tile::Water1);
                set(wx, wy, MapLayers::Anim3, Tile::Water2);
                set(wx, wy, MapLayers::Anim4, Tile::Water3);
            }

            if let Some(obj) = world.mask[i] {
                set(wx, wy, MapLayers::Mask, obj);
            }

            if let Some(obj) = world.fringe[i] {
                set(wx, wy, MapLayers::Fringe, obj);
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Application
// -----------------------------------------------------------------------------

struct State {
    instance: wgpu::Instance,
    renderer: GpuRenderer,
    system: System<FlatControls>,
    map_atlas: AtlasSet,
    map_renderer: MapRenderer,
    maps: Vec<Map>,
    frame_time: FrameTime,
    size: PhysicalSize<f32>,
    keys: HashSet<KeyCode>,
    fps: u32,
    fps_timer: f32,
}

impl State {
    fn new(event_loop: &ActiveEventLoop) -> Result<Self, Box<dyn Error>> {
        let window: Arc<Window> = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("AscendingGraphics 0.48 - Map Example")
                    .with_inner_size(PhysicalSize::new(1280, 720))
                    .with_visible(false),
            )?,
        );

        // Passing the display handle is required for GL on Wayland and harmless elsewhere.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(event_loop.owned_display_handle()),
        ));

        let compatible_surface = instance.create_surface(window.clone())?;

        let mut renderer = pollster::block_on(instance.create_device(
            window,
            AdapterOptions {
                allowed_backends: wgpu::Backends::all(),
                power: AdapterPowerSettings::HighPower,
                compatible_surface: Some(compatible_surface),
            },
            &wgpu::DeviceDescriptor {
                label: Some("map example device"),
                ..Default::default()
            },
            wgpu::PresentMode::AutoVsync,
            // We only draw maps, so only build the map pipeline.
            EnabledPipelines {
                map_pipeline: true,
                ..Default::default()
            },
        ))?;

        println!("Using adapter: {:?}", renderer.adapter().get_info().name);

        // Texture atlas that will hold every tile of the tilesheet.
        let mut map_atlas = AtlasSet::new(
            &mut renderer,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            true,
            2048,
        );

        // Split the sheet into TILE_SIZE tiles and upload them. `tiles[i]` is
        // the sheet slot i (row-major) and `tex_id` is what a Map expects as
        // TileData::id. Atlas index 0 is reserved for the empty tile.
        let tilesheet = Texture::from_image(DynamicImage::ImageRgba8(build_tilesheet()))
            .new_tilesheet("terrain", &mut map_atlas, &renderer, TILE_SIZE)
            .ok_or("failed to upload tilesheet into the atlas")?;
        let tile_ids: Vec<usize> = tilesheet.tiles.iter().map(|t| t.tex_id).collect();

        // MapRenderer owns the instance buffer and the per-map uniforms.
        let mut map_renderer = MapRenderer::new(&mut renderer, MAPS_X * MAPS_Y)?;

        let map_px = (MAP_TILES * TILE_SIZE) as f32;
        let mut maps = Vec::with_capacity((MAPS_X * MAPS_Y) as usize);

        for my in 0..MAPS_Y {
            for mx in 0..MAPS_X {
                let map = Map::new(
                    &mut renderer,
                    &mut map_renderer,
                    TILE_SIZE,
                    Vec2::new(mx as f32 * map_px, my as f32 * map_px),
                    MapZLayers::default(),
                )
                .ok_or("no free map index left in the MapRenderer")?;

                maps.push(map);
            }
        }

        fill_maps(&mut maps, &World::generate(), &tile_ids);

        // Orthographic camera: (0,0) is the bottom-left of the window, +Y is up.
        let size = renderer.size();
        let system = System::new(
            &mut renderer,
            Projection::Orthographic {
                left: 0.0,
                right: size.width,
                bottom: 0.0,
                top: size.height,
                near: 1.0,
                far: -100.0,
            },
            FlatControls::new(FlatSettings { zoom: 1.0 }),
            [size.width, size.height],
        );

        let mut state = Self {
            instance,
            renderer,
            system,
            map_atlas,
            map_renderer,
            maps,
            frame_time: FrameTime::new(),
            size,
            keys: HashSet::new(),
            fps: 0,
            fps_timer: 0.0,
        };

        state.reset_camera();
        state.renderer.window().set_visible(true);

        Ok(state)
    }

    /// Centres the world in the window at zoom 1.0.
    fn reset_camera(&mut self) {
        let world_px = Vec2::new((WORLD_W * TILE_SIZE) as f32, (WORLD_H * TILE_SIZE) as f32);
        let screen_center = Vec2::new(self.size.width, self.size.height) * 0.5;
        let translation = screen_center - world_px * 0.5;
        let controls = self.system.controls_mut();

        controls.settings_mut().zoom = 1.0;
        controls.inputs_mut().translation = Vec3::new(translation.x, translation.y, 0.0);
    }

    /// Zooms while keeping the world point under the window centre fixed.
    /// The shader computes `screen = translation + zoom * world`.
    fn zoom_by(&mut self, factor: f32) {
        let center = Vec3::new(self.size.width * 0.5, self.size.height * 0.5, 0.0);
        let controls = self.system.controls_mut();
        let old = controls.settings().zoom;
        let new = (old * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let t = controls.inputs().translation;

        controls.settings_mut().zoom = new;
        controls.inputs_mut().translation = center - (center - t) * (new / old);
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };

        match event.state {
            ElementState::Pressed => {
                match code {
                    KeyCode::Escape => event_loop.exit(),
                    KeyCode::KeyR => self.reset_camera(),
                    KeyCode::Equal | KeyCode::NumpadAdd => self.zoom_by(1.25),
                    KeyCode::Minus | KeyCode::NumpadSubtract => self.zoom_by(0.8),
                    _ => {}
                }

                self.keys.insert(code);
            }
            ElementState::Released => {
                self.keys.remove(&code);
            }
        }
    }

    fn apply_panning(&mut self, dt: f32) {
        let held = |k: &[KeyCode]| k.iter().any(|k| self.keys.contains(k));
        let mut dir = Vec3::ZERO;

        // Moving the camera right means moving the world left, etc.
        if held(&[KeyCode::KeyA, KeyCode::ArrowLeft]) {
            dir.x += 1.0;
        }
        if held(&[KeyCode::KeyD, KeyCode::ArrowRight]) {
            dir.x -= 1.0;
        }
        if held(&[KeyCode::KeyW, KeyCode::ArrowUp]) {
            dir.y -= 1.0;
        }
        if held(&[KeyCode::KeyS, KeyCode::ArrowDown]) {
            dir.y += 1.0;
        }

        if dir != Vec3::ZERO {
            let delta = dir.normalize() * PAN_SPEED * dt;
            self.system.controls_mut().inputs_mut().translation += delta;
        }
    }

    fn redraw(&mut self) -> Result<(), Box<dyn Error>> {
        self.frame_time.update();
        let dt = self.frame_time.delta_seconds();

        // Handle window resizes: new projection + depth buffer.
        let new_size = self.renderer.size();

        if new_size != self.size && new_size.width > 0.0 && new_size.height > 0.0 {
            self.size = new_size;
            self.system.set_projection(Projection::Orthographic {
                left: 0.0,
                right: new_size.width,
                bottom: 0.0,
                top: new_size.height,
                near: 1.0,
                far: -100.0,
            });
            self.renderer.update_depth_texture();
        }

        self.apply_panning(dt);

        // Upload camera, screen size and time (time drives the tile animation).
        self.system.update(&self.renderer, &self.frame_time);
        self.system
            .update_screen(&self.renderer, [self.size.width, self.size.height]);

        // Rebuild changed map vertex data and queue both of each map's
        // buffers: lower layers -> buffer layer 0, fringe -> buffer layer 1.
        for map in &mut self.maps {
            self.map_renderer
                .update(map, &mut self.renderer, &mut self.map_atlas, [0, 1]);
        }

        self.map_renderer.finalize(&mut self.renderer);

        let mut encoder =
            self.renderer
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("map example encoder"),
                });

        {
            let renderer = &self.renderer;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("map render pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: renderer
                        .frame_buffer()
                        .as_ref()
                        .ok_or("no frame buffer to render into")?,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.06,
                            b: 0.09,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: renderer.depth_buffer(),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Group 0: camera/screen/time uniforms. The shared quad
            // vertices/indices are used by every AscendingGraphics renderer.
            pass.set_bind_group(0, self.system.bind_group(), &[]);
            pass.set_vertex_buffer(0, renderer.buffer_object.vertices());
            pass.set_index_buffer(renderer.buffer_object.indices(), wgpu::IndexFormat::Uint32);

            // Ground, Mask and animated layers.
            pass.render_map(renderer, &self.map_renderer, &self.map_atlas, 0);
            // (Players / NPC sprites would be drawn here, between the layers.)
            // Fringe layers, always above everything else.
            pass.render_map(renderer, &self.map_renderer, &self.map_atlas, 1);
        }

        self.renderer
            .queue()
            .submit(std::iter::once(encoder.finish()));
        self.renderer.present()?;

        self.fps += 1;
        self.fps_timer += dt;

        if self.fps_timer >= 0.5 {
            let zoom = self.system.controls().settings().zoom;
            self.renderer.window().set_title(&format!(
                "AscendingGraphics 0.48 - Map Example | {:.0} FPS | zoom {zoom:.2}x",
                self.fps as f32 / self.fps_timer,
            ));
            self.fps = 0;
            self.fps_timer = 0.0;
        }

        Ok(())
    }
}

#[derive(Default)]
struct App {
    state: Option<State>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            match State::new(event_loop) {
                Ok(state) => self.state = Some(state),
                Err(err) => {
                    eprintln!("failed to initialise: {err}");
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };

        if window_id != state.renderer.window().id() {
            return;
        }

        match &event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                return;
            }
            WindowEvent::KeyboardInput { event, .. } => state.handle_key(event_loop, event),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                state.zoom_by(1.1f32.powf(lines));
            }
            _ => {}
        }

        // Lets the renderer resize the surface and, on RedrawRequested,
        // acquire the next frame. Returns true only when we have a frame.
        match state.renderer.update(&state.instance, &event) {
            Ok(true) => {
                if let Err(err) = state.redraw() {
                    eprintln!("render error: {err}");
                }
            }
            Ok(false) => {}
            Err(err) => eprintln!("surface error: {err}"),
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        // Render continuously so the water keeps animating.
        if let Some(state) = &self.state {
            state.renderer.window().request_redraw();
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("Controls: WASD / arrows = pan, mouse wheel or +/- = zoom, R = reset, Esc = quit");

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut App::default())?;

    Ok(())
}
