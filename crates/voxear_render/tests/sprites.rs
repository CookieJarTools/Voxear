//! 2D on a real GPU, rendering offscreen: sprites drawn pixel for pixel in
//! their own colours and in order, a tilemap's terrains blended by noise in
//! whole art pixels, and 2D lights with their shadows. Each test skips
//! itself (with a note) on machines without a usable Vulkan device.

use voxear_core::math::Vec3;
use voxear_ecs::World;
use voxear_render::{
    AntiAliasing, AntiAliasingMode, Background, Camera, Light2D, Light2DKind, PostProcess, Projection, Renderer,
    RendererSettings, ShadowCaster2D, SpriteLook, SpritePictures, SpriteRef, SpriteRenderer, TextureId, TextureSource,
    TileChunk, TileQuad, TileQuads, TileTerrain, Tonemap, Tonemapper,
};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

fn keep_image(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    }
}

/// A world seen by an orthographic camera at the origin looking along +Z,
/// `size` metres half high, over grey, with colours shown as they are.
fn world(size: f32) -> World {
    let mut world = World::new();
    let camera = Camera {
        projection: Projection::Orthographic,
        size,
        background: Background::Color { color: [0.2, 0.2, 0.2] },
        ..Camera::default()
    };
    world.spawn((camera, Transform::from_position(Vec3::new(0.0, 0.0, -10.0))));
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    let tonemap = Tonemap { mapper: Tonemapper::None, ..Tonemap::default() };
    world.insert_resource(PostProcess { anti_aliasing, tonemap, ..PostProcess::neutral() });
    world
}

/// A picture `width` by `height`, each pixel as `colour` says from its
/// column and row (row 0 the top).
fn picture(renderer: &mut Renderer, (width, height): (u32, u32), colour: impl Fn(u32, u32) -> [u8; 4]) -> TextureId {
    let rgba: Vec<u8> =
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| colour(x, y)).collect();
    renderer.add_texture(&TextureSource { name: "test picture", width, height, rgba: &rgba, srgb: true }).unwrap()
}

fn look(texture: TextureId, size: [f32; 2], pixels_per_unit: f32) -> SpriteLook {
    SpriteLook {
        texture,
        normal: None,
        rect: [0.0, 0.0, size[0], size[1]],
        picture: size,
        pixels_per_unit,
        pivot: [0.5, 0.5],
        border: [0.0; 4],
        nearest: true,
    }
}

fn frames(renderer: &mut Renderer, world: &World, count: u32) -> Vec<u8> {
    let mut time = 0.0;
    for _ in 0..count {
        time += FRAME;
        renderer.render(world, time).expect("frame renders");
    }
    renderer.read_pixels().unwrap().2
}

fn at(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * WIDTH + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 4)
}

fn guid(n: u8) -> voxear_assets::AssetGuid {
    format!("{n:032x}").parse().unwrap()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn a_sprite_shows_its_pixels_upright_and_in_its_own_colours() {
    let Some(mut renderer) = renderer() else { return };
    // 180 screen rows over 9 metres: 20 screen pixels a metre. A 4×4 picture at 2 pixels a metre is 2 m, 40 screen
    // pixels, across: each of its pixels 10 screen pixels.
    let mut world = world(4.5);
    // Red on top, green below; the right column blue.
    let texture = picture(&mut renderer, (4, 4), |x, y| match (x, y) {
        (3, _) => BLUE,
        (_, 0..2) => RED,
        _ => GREEN,
    });
    let mut pictures = SpritePictures::default();
    pictures.0.insert(SpriteRef::Picture(guid(1)), look(texture, [4.0, 4.0], 2.0));
    world.insert_resource(pictures);
    world.spawn((
        SpriteRenderer { sprite: SpriteRef::Picture(guid(1)), ..SpriteRenderer::default() },
        Transform::default(),
    ));
    let pixels = frames(&mut renderer, &world, 3);
    keep_image("sprite_upright.png", &pixels);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    assert!(near(at(&pixels, cx - 15, cy - 15), [255, 0, 0]), "red above: {:?}", at(&pixels, cx - 15, cy - 15));
    assert!(near(at(&pixels, cx - 15, cy + 15), [0, 255, 0]), "green below: {:?}", at(&pixels, cx - 15, cy + 15));
    assert!(near(at(&pixels, cx + 15, cy), [0, 0, 255]), "blue on the right: {:?}", at(&pixels, cx + 15, cy));
    // Each art pixel is a whole block of screen pixels with a hard edge: the column 5 screen pixels left of the blue
    // one's edge is all green or red, never a mix.
    for y in cy - 19..cy + 19 {
        let p = at(&pixels, cx + 9, y);
        assert!(
            p.iter().any(|&c| c > 250) && p.iter().filter(|&&c| c > 4).count() == 1,
            "pure colours at row {y}: {p:?}"
        );
    }
    assert!(near(at(&pixels, cx + 30, cy), [51, 51, 51]), "the background past it: {:?}", at(&pixels, cx + 30, cy));
}

#[test]
fn higher_orders_draw_over_lower_and_flips_mirror() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = world(4.5);
    let red = picture(&mut renderer, (2, 2), |_, _| RED);
    let halves = picture(&mut renderer, (2, 1), |x, _| if x == 0 { GREEN } else { BLUE });
    let mut pictures = SpritePictures::default();
    pictures.0.insert(SpriteRef::Picture(guid(1)), look(red, [2.0, 2.0], 1.0));
    pictures.0.insert(SpriteRef::Picture(guid(2)), look(halves, [2.0, 1.0], 1.0));
    world.insert_resource(pictures);
    let sprite = |n, order, flip_x| SpriteRenderer {
        sprite: SpriteRef::Picture(guid(n)),
        order,
        flip_x,
        ..SpriteRenderer::default()
    };
    // The halves nearer the camera, but lower in order: under the red.
    world.spawn((sprite(1, 1, false), Transform::from_position(Vec3::new(0.0, 0.0, 1.0))));
    world.spawn((sprite(2, 0, true), Transform::from_position(Vec3::new(0.0, 0.0, 0.0))));
    world.spawn((sprite(2, 0, true), Transform::from_position(Vec3::new(0.0, 2.5, 0.0))));
    let pixels = frames(&mut renderer, &world, 3);
    keep_image("sprite_order.png", &pixels);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    assert!(near(at(&pixels, cx, cy), [255, 0, 0]), "red over: {:?}", at(&pixels, cx, cy));
    // Flipped across: blue on the left, green on the right.
    let y = cy - 50;
    assert!(near(at(&pixels, cx - 10, y), [0, 0, 255]), "blue left: {:?}", at(&pixels, cx - 10, y));
    assert!(near(at(&pixels, cx + 10, y), [0, 255, 0]), "green right: {:?}", at(&pixels, cx + 10, y));
}

/// A blended tilemap 8 cells across and 4 high, its left half red and right
/// half blue, a cell a metre at 8 art pixels: the dual grid's display cells
/// over it, those on the border with two of each.
fn blended_map(renderer: &mut Renderer, roughness: f32) -> TileQuads {
    let red = picture(renderer, (8, 8), |_, _| RED);
    let blue = picture(renderer, (8, 8), |_, _| BLUE);
    let terrain = |texture| TileTerrain {
        texture,
        uv: [0.0, 1.0, 1.0, -1.0],
        pixels: [8.0, 8.0],
        roughness,
        scale: 4.0,
        animation: 0,
    };
    let cell = |x: i32, y: i32| (0..4).contains(&y).then_some(if x < 4 { 0u8 } else { 1u8 });
    let mut quads = Vec::new();
    for y in -1..4 {
        for x in -1..8 {
            // The display cell (x, y) sits over the corner where cells x..x+1 and y..y+1 meet.
            let corners = [cell(x, y + 1), cell(x + 1, y + 1), cell(x, y), cell(x + 1, y)].map(|c| c.unwrap_or(255));
            quads.push(TileQuad {
                center: [x as f32 + 1.0 - 4.0, y as f32 + 1.0 - 2.0],
                axis_x: [0.5, 0.0],
                axis_y: [0.0, 0.5],
                uv: [0.0; 4],
                texture: red,
                normal: None,
                flags: voxear_render::sprites::QUAD_BLENDED,
                corners,
                cell: [x, y],
                animation: 0,
            });
        }
    }
    TileQuads {
        chunks: vec![TileChunk { bounds: [[-5.0, -3.0], [5.0, 3.0]], quads }],
        terrains: vec![terrain(red), terrain(blue)],
        animations: Vec::new(),
        art_pixels: 8.0,
        color: [1.0; 4],
        sorting_layer: 0,
        order: 0,
        lit: true,
    }
}

#[test]
fn a_blended_tilemap_picks_one_terrain_an_art_pixel_along_a_rough_edge() {
    let Some(mut renderer) = renderer() else { return };
    // 180 rows over 6 m: 30 screen pixels a cell, 8 art pixels to a cell, so 3.75 screen pixels each.
    let mut world = world(3.0);
    let map = blended_map(&mut renderer, 0.8);
    world.spawn((map, Transform::default()));
    let pixels = frames(&mut renderer, &world, 3);
    keep_image("tilemap_blended.png", &pixels);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    assert!(near(at(&pixels, cx - 90, cy), [255, 0, 0]), "red on the left: {:?}", at(&pixels, cx - 90, cy));
    assert!(near(at(&pixels, cx + 90, cy), [0, 0, 255]), "blue on the right: {:?}", at(&pixels, cx + 90, cy));
    // Within the map, every pixel is red or blue, never a mix of them.
    let mut border = Vec::new();
    for y in cy - 50..cy + 50 {
        let mut first_blue = None;
        for x in cx - 100..cx + 100 {
            let p = at(&pixels, x, y);
            let red = near(p, [255, 0, 0]);
            assert!(red || near(p, [0, 0, 255]), "pure at {x}, {y}: {p:?}");
            if !red && first_blue.is_none() {
                first_blue = Some(x);
            }
        }
        border.push(first_blue.unwrap());
    }
    // The edge between them is roughened, not straight, and wanders less than a cell from the middle.
    let (least, most) = (*border.iter().min().unwrap(), *border.iter().max().unwrap());
    assert!(most - least >= 6, "a rough edge: from {least} to {most}");
    assert!(least + 30 > cx && most < cx + 30, "about the middle: from {least} to {most}");
    // It steps in whole art pixels: where it moves from row to row, by a multiple of an art pixel near enough.
    let rows_alike = border.windows(2).filter(|pair| pair[0] == pair[1]).count();
    assert!(rows_alike > border.len() / 2, "rows of an art pixel keep the same edge: {rows_alike} of {}", border.len());
}

#[test]
fn a_smooth_blended_edge_is_straight_down_the_middle() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = world(3.0);
    world.spawn((blended_map(&mut renderer, 0.0), Transform::default()));
    let pixels = frames(&mut renderer, &world, 3);
    keep_image("tilemap_smooth.png", &pixels);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    for y in cy - 50..cy + 50 {
        assert!(near(at(&pixels, cx - 3, y), [255, 0, 0]) && near(at(&pixels, cx + 3, y), [0, 0, 255]), "row {y}");
    }
}

#[test]
fn lights_in_2d_light_lit_sprites_and_casters_shadow_them() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = world(4.5);
    let white = picture(&mut renderer, (4, 4), |_, _| [255, 255, 255, 255]);
    let mut pictures = SpritePictures::default();
    pictures.0.insert(SpriteRef::Picture(guid(1)), look(white, [4.0, 4.0], 0.5));
    world.insert_resource(pictures);
    // A white floor 8 m across, a dim global light, a point light on the left and a wall casting a shadow to its
    // right.
    world.spawn((
        SpriteRenderer { sprite: SpriteRef::Picture(guid(1)), ..SpriteRenderer::default() },
        Transform::default(),
    ));
    let global = Light2D { kind: Light2DKind::Global, intensity: 0.1, ..Light2D::default() };
    world.spawn((global, Transform::default()));
    let point = Light2D { inner_radius: 6.0, outer_radius: 7.0, shadows: 1.0, ..Light2D::default() };
    world.spawn((point, Transform::from_position(Vec3::new(-3.0, 0.0, 0.0))));
    let wall = ShadowCaster2D { points: vec![[-0.1, -0.5], [0.1, -0.5], [0.1, 0.5], [-0.1, 0.5]], self_shadows: false };
    world.spawn((wall, Transform::from_position(Vec3::new(-1.0, 0.0, 0.0))));
    let pixels = frames(&mut renderer, &world, 3);
    keep_image("lights_2d.png", &pixels);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let lit = at(&pixels, cx - 60, cy + 40);
    let shadowed = at(&pixels, cx + 40, cy);
    let open = at(&pixels, cx + 40, cy + 40);
    assert!(lit[0] > 240, "the point light lights the floor fully: {lit:?}");
    assert!(open[0] > 240, "beside the wall's shadow too: {open:?}");
    assert!(shadowed[0] < 120 && shadowed[0] > 40, "the wall's shadow is lit only by the global light: {shadowed:?}");
}

#[test]
fn without_2d_lights_unlit_and_lit_sprites_alike_show_their_colours() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = world(4.5);
    let grey = picture(&mut renderer, (2, 2), |_, _| [128, 64, 200, 255]);
    let mut pictures = SpritePictures::default();
    pictures.0.insert(SpriteRef::Picture(guid(1)), look(grey, [2.0, 2.0], 1.0));
    world.insert_resource(pictures);
    world.spawn((
        SpriteRenderer { sprite: SpriteRef::Picture(guid(1)), ..SpriteRenderer::default() },
        Transform::default(),
    ));
    let pixels = frames(&mut renderer, &world, 3);
    let p = at(&pixels, WIDTH / 2, HEIGHT / 2);
    assert!(near(p, [128, 64, 200]), "as the picture is: {p:?}");
}
