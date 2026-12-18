#!/usr/bin/env python3
"""Makes samples/Pixels: a small top-down 2D level whose art is drawn here,
pixel by pixel, from a fixed seed. Grass, dirt and a pond blend into each
other on the dual grid; a ruin's stone walls are solid to 2D physics; a
torch, a lamp and a dim night light it, and crates cast shadows. The
torch's flame flickers, the pond's ripples drift and a meadow of tufts sways
with a wave crossing it, played by Sprite Animators and an animated tile.
Run it again after changing it; it writes the same files each time.

    python3 tools/make_2d_sample.py
"""

import base64
import random
import struct
import sys
from compression import zstd
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent / "samples" / "Pixels"

# Fixed GUIDs, so the scene's references hold from run to run.
GUID = {
    "Art/Terrain.png": "5d1a0000000000000000000000000001",
    "Art/Terrain.sprites": "5d1a0000000000000000000000000002",
    "Art/Props.png": "5d1a0000000000000000000000000003",
    "Art/Props_normals.png": "5d1a0000000000000000000000000004",
    "Art/Props.sprites": "5d1a0000000000000000000000000005",
    "Tiles/Grass.tile": "5d1a0000000000000000000000000006",
    "Tiles/Dirt.tile": "5d1a0000000000000000000000000007",
    "Tiles/Water.tile": "5d1a0000000000000000000000000008",
    "Tiles/Stone.tile": "5d1a0000000000000000000000000009",
    "Art/Pixels.spriteatlas": "5d1a000000000000000000000000000a",
    "Scenes/Pixels.scene": "5d1a000000000000000000000000000b",
    "Levels/Pixels.level": "5d1a000000000000000000000000000c",
}

T = 16  # pixels a tile, and a metre


def speckled(rng, base, spread, specks):
    """A tile of `base` with darker and lighter pixels scattered over it."""
    tile = []
    for _ in range(T * T):
        shade = rng.choice(specks) if rng.random() < spread else 0
        tile.append(tuple(max(0, min(255, c + shade)) for c in base) + (255,))
    return tile


def grass(rng):
    tile = speckled(rng, (74, 140, 62), 0.35, [-18, -10, 12])
    for _ in range(6):  # a few blades
        x, y = rng.randrange(T), rng.randrange(1, T)
        tile[y * T + x] = (120, 186, 88, 255)
        tile[(y - 1) * T + x] = (98, 168, 74, 255)
    return tile


def dirt(rng):
    tile = speckled(rng, (138, 104, 70), 0.4, [-20, -12, 10])
    for _ in range(4):  # pebbles
        x, y = rng.randrange(T), rng.randrange(T)
        tile[y * T + x] = (170, 150, 128, 255)
    return tile


def water(rng, frames=3):
    """Water's frames: the same speckles, its ripples drifting along a few pixels each frame."""
    base = speckled(rng, (52, 104, 168), 0.2, [-8, 8])
    starts = [(row, rng.randrange(T)) for row in (3, 9, 14)]
    tiles = []
    for frame in range(frames):
        tile = list(base)
        for at, (row, start) in enumerate(starts):
            drift = frame * (2 if at % 2 else -2)
            for x in range(4):
                tile[row * T + (start + drift + x) % T] = (120, 172, 220, 255)
        tiles.append(tile)
    return tiles


def stone(rng):
    tile = [(0, 0, 0, 0)] * (T * T)
    for y in range(T):
        for x in range(T):
            # Bricks two rows of 8 high, each row shifted half a brick.
            row = y // 8
            mortar = y % 8 == 7 or (x + (4 if row % 2 else 0)) % 8 == 7
            shade = rng.choice([-10, 0, 0, 8])
            base = (96, 96, 108) if mortar else (150 + shade, 146 + shade, 156 + shade)
            tile[y * T + x] = base + (255,)
    return tile


def hero():
    """A small figure in a red coat, seen from above and a little in front."""
    px = [(0, 0, 0, 0)] * (T * T)

    def put(x, y, c):
        px[y * T + x] = c + (255,)

    for y in range(2, 7):
        for x in range(5, 11):
            put(x, y, (232, 190, 150))  # head
    for x in range(5, 11):
        put(x, 2, (70, 44, 30))  # hair
        put(x, 3, (70, 44, 30))
    put(6, 5, (30, 30, 40))
    put(9, 5, (30, 30, 40))  # eyes
    for y in range(7, 13):
        for x in range(4, 12):
            put(x, y, (190, 52, 48))  # coat
    for y in range(13, 16):
        put(5, y, (50, 50, 70))
        put(6, y, (50, 50, 70))
        put(9, y, (50, 50, 70))
        put(10, y, (50, 50, 70))  # legs
    return px


def crate_and_normals():
    px, normals = [], []
    for y in range(T):
        for x in range(T):
            edge = x in (0, 15) or y in (0, 15)
            plank = y % 5 == 0
            cross = abs(x - y) <= 0 or abs(x + y - 15) <= 0
            colour = (96, 62, 34) if edge else (120, 80, 44) if plank or cross else (164, 116, 66)
            px.append(colour + (255,))
            # A bevelled box: its sides lean out, its top faces the viewer.
            nx = -0.7 if x < 2 else 0.7 if x > 13 else 0.0
            ny = 0.7 if y < 2 else -0.7 if y > 13 else 0.0
            nz = max(0.2, (1 - nx * nx - ny * ny)) ** 0.5
            normals.append((round((nx * 0.5 + 0.5) * 255), round((ny * 0.5 + 0.5) * 255), round((nz * 0.5 + 0.5) * 255), 255))
    return px, normals


def lamp():
    px = [(0, 0, 0, 0)] * (T * T)
    for y in range(4, 16):
        px[y * T + 7] = (60, 60, 70, 255)
        px[y * T + 8] = (80, 80, 92, 255)
    for y in range(1, 5):
        for x in range(5, 11):
            px[y * T + x] = (255, 214, 120, 255)
    return px


def flame(frame):
    """A torch's flame, flickering through three frames over its bracket."""
    px = [(0, 0, 0, 0)] * (T * T)
    for y in range(9, 16):
        px[y * T + 7] = (70, 50, 36, 255)
        px[y * T + 8] = (90, 64, 44, 255)
    heights = [(5, 6, 4), (6, 4, 5), (4, 5, 6)][frame]
    for x, height in zip((6, 7, 8), heights):
        for y in range(9 - height, 9):
            hot = y >= 9 - height // 2
            px[y * T + x] = (255, 236, 150, 255) if hot else (255, 146, 52, 255)
    return px


def tuft(frame):
    """A tuft of grass bending in the wind: four frames, upright to leaning over."""
    px = [(0, 0, 0, 0)] * (T * T)
    lean = [0, 1, 2, 3][frame]
    for blade, (root, height) in enumerate([(5, 7), (7, 9), (9, 8), (11, 6)]):
        for step in range(height):
            x = root + (lean * step) // height + (blade % 2) * (step // 6)
            colour = (128, 190, 92, 255) if step > height // 2 else (86, 152, 70, 255)
            px[(15 - step) * T + min(x, T - 1)] = colour
    return px


def sheet_picture(tiles):
    picture = Image.new("RGBA", (T * len(tiles), T))
    for at, tile in enumerate(tiles):
        part = Image.new("RGBA", (T, T))
        part.putdata(tile)
        picture.paste(part, (at * T, 0))
    return picture


def sheet(picture, names, normals=None):
    lines = [f'picture = "{GUID[picture]}"']
    if normals:
        lines.append(f'normal_map = "{GUID[normals]}"')
    lines += ["pixels_per_unit = 16.0", 'filter = "point"', ""]
    for at, name in enumerate(names):
        lines += ["[[sprite]]", f"id = {at}", f'name = "{name}"', f"rect = [{at * T}, 0, {T}, {T}]", "pivot = [0.5, 0.5]", ""]
    return "\n".join(lines)


# The cells, saved as the engine saves them (see `two_d::tile_cells`).
def varint(n, out):
    while True:
        byte = n & 0x7F
        n >>= 7
        if n == 0:
            out.append(byte)
            return
        out.append(byte | 0x80)


def zigzag(n):
    return ((n << 1) ^ (n >> 31)) & 0xFFFFFFFF


def cells_text(cells):
    chunks = {}
    for (x, y), tile in cells.items():
        chunk = (x // 16, y // 16)
        chunks.setdefault(chunk, [0] * 256)[(y % 16) * 16 + x % 16] = tile
    plain = bytearray()
    varint(len(chunks), plain)
    for chunk in sorted(chunks):
        varint(zigzag(chunk[0]), plain)
        varint(zigzag(chunk[1]), plain)
        tiles, at = chunks[chunk], 0
        while at < 256:
            run = 1
            while at + run < 256 and tiles[at + run] == tiles[at]:
                run += 1
            varint(run, plain)
            varint(tiles[at], plain)
            at += run
    packed = bytes([1]) + struct.pack("<I", len(plain)) + zstd.compress(bytes(plain), level=9)
    return base64.b64encode(packed).decode()


def ground_cells():
    """Grass everywhere, a dirt path across, and a pond: 1 grass, 2 dirt, 3 water."""
    cells = {}
    for y in range(-7, 7):
        for x in range(-12, 12):
            tile = 1
            if abs(y + 0.5 - 0.25 * x) < 1.2 or (-9 <= x <= -2 and -5 <= y <= 0):
                tile = 2
            if (x - 6) ** 2 + (y - 2.5) ** 2 < 7.5:
                tile = 3
            cells[(x, y)] = tile
    return cells


def wall_cells():
    """A ruined room's walls, with a door and a fallen corner."""
    cells = {}
    for x in range(-9, -1):
        for y in (-5, 0):
            cells[(x, y)] = 1
    for y in range(-5, 1):
        for x in (-9, -2):
            cells[(x, y)] = 1
    for gone in [(-6, -5), (-5, -5), (-2, 0), (-3, 0)]:
        cells.pop(gone, None)
    return cells


def tile(kind, sprite, priority=0, collider=False, frames=1, fps=8.0):
    lines = [f'kind = "{kind}"', f'sprite = "{sprite}"']
    if not collider:
        lines.append("collider = false")
    if kind == "terrain":
        lines += [f"priority = {priority}", "roughness = 0.6", "noise_scale = 4.0"]
    if frames > 1:
        lines += ["", "[animation]", f"frames = {frames}", f"fps = {fps}"]
    return "\n".join(lines) + "\n"


def tuft_places():
    """Where the meadow's tufts stand: on grass, off the path, the pond and the ruin."""
    rng = random.Random(7)
    cells = ground_cells()
    walls = {(x, y) for x in range(-10, 0) for y in range(-6, 2)}
    places = []
    while len(places) < 48:
        x, y = rng.uniform(-11.5, 11.5), rng.uniform(-6.5, 6.5)
        cell = (int(x // 1), int(y // 1))
        if cells.get(cell) == 1 and cell not in walls:
            places.append((round(x, 2), round(y, 2)))
    return places


def scene():
    terrain, props = GUID["Art/Terrain.sprites"], GUID["Art/Props.sprites"]
    grass, dirt, water, stone = (GUID[f"Tiles/{name}.tile"] for name in ("Grass", "Dirt", "Water", "Stone"))
    objs = [
        """[[obj]]
id = 1
name = "Main Camera"
position = [0.0, 0.0, -10.0]
camera = { projection = "orthographic", size = 5.625 }
pixel_perfect_camera = { pixels_per_unit = 16.0, reference = [320, 180] }""",
        """[[obj]]
id = 2
name = "Grid"
grid = { cell_size = [1.0, 1.0] }""",
        f"""[[obj]]
id = 3
name = "Ground"
parent = 2
tilemap = {{ tiles = ["{grass}", "{dirt}", "{water}"], cells = "{cells_text(ground_cells())}" }}""",
        f"""[[obj]]
id = 4
name = "Walls"
parent = 2
tilemap = {{ tiles = ["{stone}"], order = 1, cells = "{cells_text(wall_cells())}" }}
tilemap_collider2d = {{ merge = "outline" }}""",
        """[[obj]]
id = 5
name = "Night"
light2d = { kind = "global", color = [0.45, 0.55, 0.9], intensity = 0.3 }""",
        f"""[[obj]]
id = 6
name = "Hero"
position = [-5.5, -2.5, 0.0]
sprite_renderer = {{ sprite = "{props}#0", order = 2 }}""",
        f"""[[obj]]
id = 7
name = "Torch"
position = [-4.0, -1.5, 0.0]
sprite_renderer = {{ sprite = "{props}#3", order = 2, lit = false }}
sprite_animator = {{ frames = 3, fps = 9.0, random_start = true }}
light2d = {{ color = [1.0, 0.62, 0.3], intensity = 1.6, inner_radius = 0.5, outer_radius = 6.0, height = 0.8, shadows = 0.85 }}""",
        f"""[[obj]]
id = 8
name = "Lamp"
position = [3.5, -3.0, 0.0]
sprite_renderer = {{ sprite = "{props}#2", order = 2 }}""",
        f"""[[obj]]
id = 9
name = "Lamp Light"
parent = 8
position = [0.0, 0.4, 0.0]
rotation = [0.0, 0.0, 150.0]
light2d = {{ kind = "spot", color = [1.0, 0.9, 0.6], intensity = 1.4, outer_radius = 7.0, inner_angle = 40.0, outer_angle = 80.0, shadows = 0.7 }}""",
    ]
    for at, (x, y) in enumerate([(-6.5, -3.5), (-3.5, -3.5), (1.5, -1.5)]):
        objs.append(
            f"""[[obj]]
id = {10 + at}
name = "Crate {at + 1}"
position = [{x}, {y}, 0.0]
sprite_renderer = {{ sprite = "{props}#1", order = 2 }}
shadow_caster2d = {{}}
collider2d = {{ size = [1.0, 1.0] }}"""
        )
    # The meadow: tufts swaying with a wave crossing them, quicker in gusts.
    objs.append('[[obj]]\nid = 19\nname = "Meadow"')
    for at, (x, y) in enumerate(tuft_places()):
        objs.append(
            f"""[[obj]]
id = {20 + at}
name = "Tuft {at + 1}"
parent = 19
position = [{x}, {y}, 0.0]
sprite_renderer = {{ sprite = "{props}#6", order = 1 }}
sprite_animator = {{ frames = 4, fps = 5.0, mode = "ping_pong", ripple = 0.12, wind = 1.0 }}"""
        )
    del terrain
    return "format = 1\n\n" + "\n\n".join(objs) + "\n"


def write(path, data):
    target = ROOT / path
    target.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(data, Image.Image):
        data.save(target)
    else:
        target.write_text(data)
    if path in GUID:
        (ROOT / f"{path}.meta").write_text(f'guid = "{GUID[path]}"\n')


def main():
    rng = random.Random(2026)
    write("voxear.toml", '[project]\nname = "Pixels"\nstart_level = "Levels/Pixels.level"\n')
    write("Levels/Pixels.level", 'format = 1\n[[scene]]\nscene = "Scenes/Pixels.scene"\n')
    write("Art/Terrain.png", sheet_picture([grass(rng), dirt(rng), *water(rng), stone(rng)]))
    write("Art/Terrain.sprites", sheet("Art/Terrain.png", ["Grass", "Dirt", "Water 1", "Water 2", "Water 3", "Stone"]))
    crate, crate_normals = crate_and_normals()
    flat = [(128, 128, 255, 255)] * (T * T)
    animated = [flame(0), flame(1), flame(2), tuft(0), tuft(1), tuft(2), tuft(3)]
    write("Art/Props.png", sheet_picture([hero(), crate, lamp(), *animated]))
    write("Art/Props_normals.png", sheet_picture([flat, crate_normals, flat] + [flat] * len(animated)))
    names = ["Hero", "Crate", "Lamp", "Flame 1", "Flame 2", "Flame 3", "Tuft 1", "Tuft 2", "Tuft 3", "Tuft 4"]
    write("Art/Props.sprites", sheet("Art/Props.png", names, "Art/Props_normals.png"))
    terrain = GUID["Art/Terrain.sprites"]
    write("Tiles/Grass.tile", tile("terrain", f"{terrain}#0", priority=1))
    write("Tiles/Dirt.tile", tile("terrain", f"{terrain}#1", priority=0))
    write("Tiles/Water.tile", tile("terrain", f"{terrain}#2", priority=2, collider=True, frames=3, fps=3.0))
    write("Tiles/Stone.tile", tile("plain", f"{terrain}#5", collider=True))
    sheets = ", ".join(f'"{GUID[path]}"' for path in ("Art/Terrain.sprites", "Art/Props.sprites"))
    write("Art/Pixels.spriteatlas", f"sheets = [{sheets}]\n")
    write("Scenes/Pixels.scene", scene())
    print(f"wrote {ROOT}", file=sys.stderr)


if __name__ == "__main__":
    main()
