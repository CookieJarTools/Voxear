//! 2D in a level: a sprite sheet's sprites drawn by a Sprite Renderer and by
//! a tilemap's tiles, painted through the tilemap's commands; a Tilemap
//! Collider 2D that a falling box lands on; a scene saved with its cells
//! and read back; a Pixel Perfect Camera drawing each art pixel as a whole
//! screen pixel; and a build that packs the sheet into its atlas, the game
//! drawing from that. The drawing parts skip themselves without a GPU.

use voxear_assets::AssetKind;
use voxear_ecs::Entity;
use voxear_engine::{
    Content, ContentSettings, Engine, Game, Project, content_build, scene_file,
    two_d::{scripts, sheets::SpriteSheet, tilemaps::Tilemap},
};
use voxear_physics2d::scene::PartsCollider2D;
use voxear_render::{Renderer, RendererSettings};
use voxear_scene::{Name, Transform};

const FRAME: f32 = 1.0 / 60.0;
const PICTURE: &str = "0000000000000000000000000000a001";
const SHEET: &str = "0000000000000000000000000000a002";
const GRASS: &str = "0000000000000000000000000000a003";
const STONE: &str = "0000000000000000000000000000a004";
const ATLAS: &str = "0000000000000000000000000000a005";

/// Grass on the left, stone on the right, a pixel of each in the corners
/// of the other so a mixed-up rectangle shows.
fn picture() -> Vec<u8> {
    let mut rgba = Vec::with_capacity(32 * 16 * 4);
    for _ in 0..16 {
        for x in 0..32 {
            rgba.extend_from_slice(if x < 16 { &[40, 200, 60, 255] } else { &[130, 130, 140, 255] });
        }
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 32, 16);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
    png
}

fn scene() -> String {
    format!(
        r#"format = 1

[[obj]]
id = 1
name = "Main Camera"
position = [0.0, 0.0, -10.0]
camera = {{ projection = "orthographic", size = 3.0 }}
pixel_perfect_camera = {{ pixels_per_unit = 16.0, reference = [320, 180] }}

[[obj]]
id = 2
name = "Ground"
grid = {{ cell_size = [1.0, 1.0] }}
tilemap = {{ tiles = ["{GRASS}", "{STONE}"] }}
tilemap_collider2d = {{ merge = "outline" }}

[[obj]]
id = 3
name = "Crate"
position = [0.0, 3.0, 0.0]
collider2d = {{ size = [1.0, 1.0] }}
rigidbody2d = {{ fixed_rotation = true }}
sprite_renderer = {{ sprite = "{SHEET}#0" }}
"#
    )
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let sheet = format!(
        "picture = \"{PICTURE}\"\npixels_per_unit = 16.0\nfilter = \"point\"\n\n[[sprite]]\nid = 0\nname = \"Grass\"\nrect = [0, 0, 16, 16]\npivot = [0.5, 0.5]\n\n[[sprite]]\nid = 1\nname = \"Stone\"\nrect = [16, 0, 16, 16]\npivot = [0.5, 0.5]\n"
    );
    let files: [(&str, Vec<u8>); 10] = [
        ("voxear.toml", b"[project]\nname = \"Flat\"\nstart_level = \"Levels/Main.level\"\n".to_vec()),
        ("Levels/Main.level", b"format = 1\n[[scene]]\nscene = \"Scenes/Main.scene\"\n".to_vec()),
        ("Scenes/Main.scene", scene().into_bytes()),
        ("Art/Tiles.png", picture()),
        ("Art/Tiles.png.meta", format!("guid = \"{PICTURE}\"\n").into_bytes()),
        ("Art/Tiles.sprites", sheet.into_bytes()),
        ("Art/Tiles.sprites.meta", format!("guid = \"{SHEET}\"\n").into_bytes()),
        ("Tiles/Grass.tile", format!("sprite = \"{SHEET}#0\"\n").into_bytes()),
        ("Tiles/Grass.tile.meta", format!("guid = \"{GRASS}\"\n").into_bytes()),
        ("Tiles/Stone.tile", format!("sprite = \"{SHEET}#1\"\n").into_bytes()),
    ];
    let more: [(&str, Vec<u8>); 3] = [
        ("Tiles/Stone.tile.meta", format!("guid = \"{STONE}\"\n").into_bytes()),
        ("Art/Main.spriteatlas", format!("sheets = [\"{SHEET}\"]\n").into_bytes()),
        ("Art/Main.spriteatlas.meta", format!("guid = \"{ATLAS}\"\n").into_bytes()),
    ];
    for (path, bytes) in files.into_iter().chain(more) {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    dir
}

fn named(game: &Game, name: &str) -> Entity {
    game.engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == name).unwrap().0
}

/// Ground of stone, two cells deep, topped with a row of grass, from x = -6
/// to 5, its top at y = 0.
fn paint(game: &mut Game) {
    let ground = named(game, "Ground");
    let world = &mut game.engine.world;
    assert_eq!(scripts::cells(world, ground, &format!("fill -6 -3 5 -2 {STONE}")).unwrap(), "24");
    assert_eq!(scripts::cells(world, ground, &format!("fill -6 -1 5 -1 {GRASS}")).unwrap(), "12");
}

#[test]
fn a_crate_falls_onto_painted_ground_and_the_ground_saves_with_its_cells() {
    let dir = project();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    paint(&mut game);
    for _ in 0..150 {
        game.tick(FRAME, None);
    }
    let ground = named(&game, "Ground");
    let parts = game.engine.world.get::<PartsCollider2D>(ground).expect("the cells made solid");
    assert_eq!(parts.parts.len(), 1, "one outline round them all: {:?}", parts.parts);
    let crate_at = game.engine.world.get::<Transform>(named(&game, "Crate")).unwrap().position;
    assert!((crate_at.y - 0.5).abs() < 0.05 && crate_at.x.abs() < 0.05, "resting on the grass: {crate_at:?}");

    let objs = ["Main Camera", "Ground", "Crate"].map(|name| named(&game, name));
    let saved = scene_file::capture(&game.engine.world, &mut game.content, &objs);
    let text = toml::to_string(&saved).unwrap();
    assert!(text.len() < 1200, "the cells kept small: {} bytes\n{text}", text.len());
    let read = scene_file::parse(&text, "saved").unwrap();
    let map = read.objs.iter().find_map(|obj| obj.tilemap.clone()).expect("the tilemap saved");
    let painted = game.engine.world.get::<Tilemap>(ground).unwrap();
    assert_eq!(&map, painted);
    assert_eq!(map.cells.count(), 36);
    assert_eq!(map.tile(0, -1), Some(GRASS.parse().unwrap()));
    assert_eq!(map.tile(0, -3), Some(STONE.parse().unwrap()));
    assert!(read.objs.iter().any(|obj| obj.pixel_perfect_camera.is_some() && obj.grid.is_none()));
    assert!(read.objs.iter().any(|obj| obj.sprite_renderer.is_some()));
}

#[test]
fn a_build_packs_the_sheet_into_its_atlas_and_ships_no_loose_picture() {
    let dir = project();
    let output = dir.path().join("Built");
    let settings = ContentSettings { merge_below_kb: 0, ..ContentSettings::default() };
    let report = content_build::build(dir.path(), &output, &settings, &[]).unwrap();
    let shipped: Vec<&String> = report.bundles.iter().flat_map(|bundle| &bundle.assets).collect();
    assert!(shipped.iter().any(|path| *path == "Art/Main.spriteatlas"), "{shipped:?}");
    assert!(!shipped.iter().any(|path| *path == "Art/Tiles.png"), "drawn from the atlas: {shipped:?}");

    let mut built = Content::open_bundles(dir.path(), &output).unwrap();
    let (text, _) = built.asset_text(SHEET.parse().unwrap(), AssetKind::SpriteSheet).unwrap();
    let sheet = SpriteSheet::from_toml(&text).unwrap();
    assert_eq!(sheet.packed, Some(ATLAS.parse().unwrap()));
    let packed = built.read("Art/Main.spriteatlas.packed.png").expect("the atlas's picture beside it");
    assert!(packed.starts_with(b"\x89PNG"));
}

/// The picture drawn last, kept as `name` where `VOXEAR_TEST_OUTPUT` says.
fn picture_of(renderer: &mut Renderer, name: &str) -> (u32, Vec<u8>) {
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    if let Ok(out) = std::env::var("VOXEAR_TEST_OUTPUT") {
        let file = std::fs::File::create(std::path::Path::new(&out).join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    (width, pixels)
}

fn at((width, pixels): &(u32, Vec<u8>), x: u32, y: u32) -> [i32; 3] {
    let at = ((y * width + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]].map(i32::from)
}

fn green([r, g, b]: [i32; 3]) -> bool {
    g > r + 60 && g > b + 60
}

fn grey([r, g, b]: [i32; 3]) -> bool {
    (r - g).abs() < 20 && b >= g && b - r < 30 && r > 40
}

/// Draws the level as its game would, from its files or from built content.
fn drawn(renderer: &mut Renderer, game: &mut Game, name: &str) -> (u32, Vec<u8>) {
    paint(game);
    for _ in 0..150 {
        game.tick(FRAME, Some(renderer));
        renderer.render(&game.engine.world, 1.0).unwrap();
    }
    picture_of(renderer, name)
}

#[test]
fn sprites_and_tiles_are_drawn_a_whole_screen_pixel_to_an_art_pixel_from_files_or_an_atlas() {
    let Ok(mut renderer) = Renderer::new_offscreen(320, 180, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let dir = project();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(Some(&mut renderer)).unwrap();
    let shot = drawn(&mut renderer, &mut game, "2d level.png");
    // The Pixel Perfect Camera sizes the camera to 5.625 m up, 16 screen pixels a metre: the ground's 12 cells from
    // column 64 to 256, the grass's top at row 90, the stone's at 106, the crate from row 74 to 90 about the middle.
    let camera = named(&game, "Main Camera");
    let size = game.engine.world.get::<voxear_render::Camera>(camera).unwrap().size;
    assert_eq!(size, 5.625);
    for (x, y, what, wanted) in [
        (80, 91, "grass", green as fn([i32; 3]) -> bool),
        (240, 105, "grass's last row", green),
        (80, 106, "stone's first row", grey),
        (200, 130, "stone", grey),
        (160, 82, "the crate", green),
        (152, 75, "the crate's corner", green),
    ] {
        assert!(wanted(at(&shot, x, y)), "{what} at {x}, {y}: {:?}", at(&shot, x, y));
    }
    for (x, y, what) in [(160, 72, "above the crate"), (80, 89, "above the grass"), (168, 82, "beside the crate")] {
        assert!(!green(at(&shot, x, y)), "{what} at {x}, {y}: {:?}", at(&shot, x, y));
    }

    // Built, the sheet draws from its atlas's picture just as it did from its own.
    let output = dir.path().join("Built");
    let settings = ContentSettings { merge_below_kb: 0, ..ContentSettings::default() };
    content_build::build(dir.path(), &output, &settings, &[]).unwrap();
    let mut built = Game::with_content(
        Project::open(dir.path()).unwrap(),
        Engine::new(),
        Content::open_bundles(dir.path(), &output).unwrap(),
    );
    built.start(Some(&mut renderer)).unwrap();
    let packed = drawn(&mut renderer, &mut built, "2d level built.png");
    for (x, y) in [(80, 91), (80, 106), (200, 130), (160, 82), (168, 82), (160, 72)] {
        let (built, files) = (at(&packed, x, y), at(&shot, x, y));
        assert!(
            built.iter().zip(files).all(|(a, b)| (a - b).abs() <= 3),
            "the same at {x}, {y}: {built:?} and {files:?}"
        );
    }
}

/// A copy of `samples/Pixels`, which its test draws.
fn pixels_copy() -> tempfile::TempDir {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.path().is_dir() {
                true => copy(&entry.path(), &to.join(&name)),
                false => drop(std::fs::copy(entry.path(), to.join(&name)).unwrap()),
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    copy(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Pixels"), dir.path());
    dir
}

#[test]
fn the_pixels_sample_draws_its_night_lit_by_the_torch_with_its_ruin_solid() {
    let Ok(mut renderer) = Renderer::new_offscreen(320, 180, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let dir = pixels_copy();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(Some(&mut renderer)).unwrap();
    for _ in 0..20 {
        game.tick(FRAME, Some(&mut renderer));
        renderer.render(&game.engine.world, 1.0).unwrap();
    }
    let shot = picture_of(&mut renderer, "pixels sample.png");
    let walls = game.engine.world.get::<PartsCollider2D>(named(&game, "Walls")).expect("the ruin's walls solid");
    assert!(!walls.parts.is_empty());
    let light = |x: u32, y: u32| at(&shot, x, y).iter().sum::<i32>();
    // The torch stands at (-4, -1.5): 16 pixels a metre from the middle, (96, 114) on the screen.
    let (near, far) = (light(100, 110), light(300, 20));
    assert!(near > far + 120, "the torch lights round it: {near} against {far} far off");
    // The pond, at (6, 2.5), is blue under the night.
    let [r, g, b] = at(&shot, 256, 50);
    assert!(b > r + 15 && b > g, "the pond: {:?}", [r, g, b]);
    // Half a second on, the flame, the pond's ripples (3 frames a second) and the meadow have moved, and nothing else.
    for _ in 0..30 {
        game.tick(FRAME, Some(&mut renderer));
        renderer.render(&game.engine.world, 1.0).unwrap();
    }
    let later = picture_of(&mut renderer, "pixels sample later.png");
    let moved = |x0: u32, y0: u32, x1: u32, y1: u32| {
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                // More than the dither, which moves a level or two each frame.
                let change: i32 = at(&shot, x, y).iter().zip(at(&later, x, y)).map(|(a, b)| (a - b).abs()).sum();
                count += usize::from(change > 24);
            }
        }
        count
    };
    let pond = moved(220, 20, 290, 80);
    let everywhere = moved(0, 0, 320, 180);
    assert!(pond > 10, "the pond's ripples drift: {pond} pixels changed");
    assert!(everywhere > pond + 20, "the flame and the tufts move too: {everywhere} pixels changed");
    assert!(everywhere < 320 * 180 / 4, "the rest stays put: {everywhere} pixels changed");
}
