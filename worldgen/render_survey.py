#!/usr/bin/env python3
"""Render a sci-fi orbital geological survey PNG matching data/world/map.txt 1-to-1."""

import json
import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent
OUT_PATH = ROOT / "orbital_survey.png"

MAP_W, MAP_H = 1900, 850  # matches 76x34 aspect ratio exactly (25 px/cell)
PAD_L, PAD_R, PAD_T, PAD_B = 76, 76, 116, 134
CANVAS_W = MAP_W + PAD_L + PAD_R
CANVAS_H = MAP_H + PAD_T + PAD_B

# Approximate elevation (0..255, sea level = 55) for each symbol in data/world/map.txt.
CHAR_ELEV = {
    "~": 14.0,
    "o": 36.0,   # deep impact crater basin
    "w": 62.0,   # coastal wetland / marsh
    ",": 84.0,   # plains / scrub
    '"': 88.0,   # savanna / tall grass
    "*": 78.0,   # Firstfall right on the bay shoreline
    "%": 108.0,  # brush / low hills
    "T": 122.0,  # forest / taiga
    "&": 116.0,  # wetland forest / jungle
    ".": 152.0,  # rocky foothills / barrens
    "^": 208.0,  # mountain range / peaks
}

# Subtle biome tint (R, G, B) blended into the sci-fi orbital slate-teal ramp.
CHAR_TINT = {
    "~": (8, 28, 46),
    "o": (26, 22, 42),
    "w": (20, 62, 68),
    ",": (26, 56, 62),
    '"': (38, 66, 62),
    "*": (58, 72, 68),
    "%": (30, 64, 68),
    "T": (22, 68, 58),
    "&": (18, 72, 60),
    ".": (54, 72, 82),
    "^": (92, 116, 128),
}


def load_font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    candidates = (
        [
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ]
        if bold
        else [
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
    )
    for path in candidates:
        if Path(path).exists():
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def fbm_noise(h: int, w: int, seed: int = 42) -> np.ndarray:
    """Deterministic multi-octave value noise in [-1, 1] for subtle orbital relief."""
    rng = np.random.default_rng(seed)
    acc = np.zeros((h, w), dtype=np.float32)
    amp = 0.55
    for grid_h, grid_w in [(18, 40), (36, 80), (72, 160), (144, 320)]:
        coarse = rng.uniform(-1.0, 1.0, (grid_h, grid_w)).astype(np.float32)
        up = np.asarray(
            Image.fromarray(((coarse + 1.0) * 127.5).astype(np.uint8)).resize(
                (w, h), Image.Resampling.BICUBIC
            ),
            dtype=np.float32,
        )
        acc += ((up / 127.5) - 1.0) * amp
        amp *= 0.5
    return np.clip(acc, -1.0, 1.0)


def load_map_grid() -> tuple[list[str], np.ndarray, np.ndarray, np.ndarray]:
    lines = (REPO / "data" / "world" / "map.txt").read_text().splitlines()
    rows = len(lines)
    cols = max(len(l) for l in lines)
    elev_grid = np.zeros((rows, cols), dtype=np.float32)
    ocean_grid = np.zeros((rows, cols), dtype=np.float32)
    tint_grid = np.zeros((rows, cols, 3), dtype=np.float32)
    for r, line in enumerate(lines):
        for c, ch in enumerate(line):
            elev_grid[r, c] = CHAR_ELEV.get(ch, 84.0)
            ocean_grid[r, c] = 1.0 if ch == "~" else 0.0
            tint_grid[r, c] = CHAR_TINT.get(ch, (28, 56, 64))
    return lines, elev_grid, ocean_grid, tint_grid


def build_base_terrain() -> tuple[np.ndarray, np.ndarray, list[str], tuple[int, int]]:
    lines, elev_grid, ocean_grid, tint_grid = load_map_grid()
    rows, cols = elev_grid.shape
    noise = fbm_noise(MAP_H, MAP_W, seed=442)

    # Upscale & smooth ocean mask organically so the coastline matches map.txt 1-to-1
    # without looking like ASCII squares.
    ocean_up = np.asarray(
        Image.fromarray((ocean_grid * 255).astype(np.uint8))
        .resize((MAP_W, MAP_H), Image.Resampling.BICUBIC)
        .filter(ImageFilter.GaussianBlur(radius=9.0)),
        dtype=np.float32,
    ) / 255.0
    ocean_score = ocean_up + noise * 0.075
    ocean_mask = ocean_score > 0.49

    # Upscale & smooth elevation DEM with subtle procedural relief.
    elev_up = np.asarray(
        Image.fromarray(elev_grid.astype(np.uint8))
        .resize((MAP_W, MAP_H), Image.Resampling.BICUBIC)
        .filter(ImageFilter.GaussianBlur(radius=14.0)),
        dtype=np.float32,
    )
    elev_smooth = elev_up + noise * 11.0
    elev_relief = elev_up + noise * 22.0

    # Upscale biome tint softly for subtle land variation.
    tint_up = np.asarray(
        Image.fromarray(tint_grid.astype(np.uint8))
        .resize((MAP_W, MAP_H), Image.Resampling.BICUBIC)
        .filter(ImageFilter.GaussianBlur(radius=10.0)),
        dtype=np.float32,
    )

    # Hillshade from relief DEM.
    gy, gx = np.gradient(elev_relief * 0.55)
    az = math.radians(315)
    alt = math.radians(40)
    slope = np.pi / 2.0 - np.arctan(np.hypot(gx, gy))
    aspect = np.arctan2(-gx, gy)
    shade = np.clip(
        np.sin(alt) * np.sin(slope) + np.cos(alt) * np.cos(slope) * np.cos(az - aspect),
        0.30,
        1.0,
    )

    rgb = np.zeros((MAP_H, MAP_W, 3), dtype=np.float32)

    # Ocean bathymetry: deep navy offshore -> luminous shelf near coastline.
    shelf = np.clip(1.0 - (ocean_score - 0.49) / 0.51, 0.0, 1.0)
    rgb[ocean_mask, 0] = 5 + shelf[ocean_mask] * 16
    rgb[ocean_mask, 1] = 15 + shelf[ocean_mask] * 42
    rgb[ocean_mask, 2] = 28 + shelf[ocean_mask] * 58

    # Land: blend smoothed elevation ramp with biome tint + hillshade.
    land = ~ocean_mask
    e_norm = np.clip((elev_smooth - 55.0) / 170.0, 0.0, 1.0)
    stops = [0.00, 0.22, 0.48, 0.74, 1.00]
    hr = np.interp(e_norm, stops, [20, 28, 44, 78, 146])
    hg = np.interp(e_norm, stops, [46, 62, 86, 122, 184])
    hb = np.interp(e_norm, stops, [58, 72, 96, 132, 194])

    br = hr * 0.58 + tint_up[:, :, 0] * 0.42
    bg = hg * 0.58 + tint_up[:, :, 1] * 0.42
    bb = hb * 0.58 + tint_up[:, :, 2] * 0.42

    rgb[land, 0] = br[land] * (0.55 + 0.60 * shade[land])
    rgb[land, 1] = bg[land] * (0.55 + 0.60 * shade[land])
    rgb[land, 2] = bb[land] * (0.55 + 0.60 * shade[land])

    # Topographic contour lines from smoothed elevation.
    def contour_mask(src: np.ndarray, step: float) -> np.ndarray:
        band = np.floor(src / step)
        edge = np.zeros_like(band, dtype=bool)
        edge[:, 1:] |= band[:, 1:] != band[:, :-1]
        edge[1:, :] |= band[1:, :] != band[:-1, :]
        return edge

    minor = contour_mask(elev_smooth, 14.0) & land
    major = contour_mask(elev_smooth, 42.0) & land
    ocean_iso = contour_mask(ocean_score * 100.0, 15.0) & ocean_mask

    rgb[ocean_iso] = rgb[ocean_iso] * 0.72 + np.array([32, 112, 138]) * 0.28
    rgb[minor] = rgb[minor] * 0.68 + np.array([62, 168, 184]) * 0.32
    rgb[major] = rgb[major] * 0.40 + np.array([102, 232, 240]) * 0.60

    # Glowing coastline edge.
    coast = np.zeros((MAP_H, MAP_W), dtype=bool)
    coast[:, 1:] |= ocean_mask[:, 1:] != ocean_mask[:, :-1]
    coast[1:, :] |= ocean_mask[1:, :] != ocean_mask[:-1, :]
    rgb[coast] = np.array([80, 238, 244])

    return np.clip(rgb, 0, 255).astype(np.uint8), coast, lines, (rows, cols)


def marker_pos(lines: list[str], rows: int, cols: int, target: str) -> tuple[float, float] | None:
    pts = [
        ((c + 0.5) / cols * MAP_W, (r + 0.5) / rows * MAP_H)
        for r, line in enumerate(lines)
        for c, ch in enumerate(line)
        if ch == target
    ]
    if not pts:
        return None
    return (sum(p[0] for p in pts) / len(pts), sum(p[1] for p in pts) / len(pts))


def draw_grid_and_scanlines(canvas: Image.Image, font_sm: ImageFont.FreeTypeFont) -> None:
    overlay = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(overlay)

    for y in range(PAD_T, PAD_T + MAP_H, 4):
        d.line([(PAD_L, y), (PAD_L + MAP_W, y)], fill=(0, 0, 0, 24), width=1)

    cols, rows = 12, 6
    for i in range(cols + 1):
        x = PAD_L + int(i * MAP_W / cols)
        d.line([(x, PAD_T), (x, PAD_T + MAP_H)], fill=(70, 215, 225, 34), width=1)
        if 0 < i < cols:
            label = f"E{i:02d}"
            d.text((x - 10, PAD_T - 20), label, fill=(115, 210, 220, 185), font=font_sm)
            d.text((x - 10, PAD_T + MAP_H + 6), label, fill=(115, 210, 220, 185), font=font_sm)

    for j in range(rows + 1):
        y = PAD_T + int(j * MAP_H / rows)
        d.line([(PAD_L, y), (PAD_L + MAP_W, y)], fill=(70, 215, 225, 34), width=1)
        if 0 < j < rows:
            label = f"N{rows - j:02d}"
            d.text((PAD_L - 36, y - 7), label, fill=(115, 210, 220, 185), font=font_sm)
            d.text((PAD_L + MAP_W + 10, y - 7), label, fill=(115, 210, 220, 185), font=font_sm)

    canvas.alpha_composite(overlay)


def draw_markers(canvas: Image.Image, lines: list[str], rows: int, cols: int, font_md, font_sm) -> None:
    ff = marker_pos(lines, rows, cols, "*")
    cr = marker_pos(lines, rows, cols, "o")
    overlay = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(overlay)

    if cr is not None:
        cx, cy = PAD_L + cr[0], PAD_T + cr[1]
        for rad, alpha in [(28, 95), (15, 190)]:
            d.ellipse([cx - rad, cy - rad, cx + rad, cy + rad], outline=(235, 110, 255, alpha), width=2)
        d.line([(cx + 22, cy - 16), (cx + 76, cy - 52), (cx + 230, cy - 52)], fill=(235, 130, 255, 220), width=1)
        d.text((cx + 82, cy - 72), "IMPACT CRATER", fill=(235, 165, 255, 255), font=font_sm)

    if ff is not None:
        fx, fy = PAD_L + ff[0], PAD_T + ff[1]
        glow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
        gd = ImageDraw.Draw(glow)
        gd.ellipse([fx - 32, fy - 32, fx + 32, fy + 32], fill=(255, 185, 64, 105))
        glow = glow.filter(ImageFilter.GaussianBlur(10))
        canvas.alpha_composite(glow)

        for rad, alpha in [(38, 120), (20, 185), (9, 255)]:
            d.ellipse([fx - rad, fy - rad, fx + rad, fy + rad], outline=(255, 194, 72, alpha), width=2)
        d.ellipse([fx - 4, fy - 4, fx + 4, fy + 4], fill=(255, 232, 160, 255))
        d.line([(fx - 46, fy), (fx - 14, fy)], fill=(255, 194, 72, 220), width=1)
        d.line([(fx + 14, fy), (fx + 46, fy)], fill=(255, 194, 72, 220), width=1)
        d.line([(fx, fy - 46), (fx, fy - 14)], fill=(255, 194, 72, 220), width=1)
        d.line([(fx, fy + 14), (fx, fy + 46)], fill=(255, 194, 72, 220), width=1)

        d.line([(fx + 22, fy + 22), (fx + 74, fy + 62), (fx + 278, fy + 62)], fill=(255, 194, 72, 235), width=2)
        d.text((fx + 80, fy + 40), "FIRSTFALL  [0, 0]", fill=(255, 212, 110, 255), font=font_md)
        d.text((fx + 80, fy + 67), "COASTAL SETTLEMENT", fill=(215, 170, 95, 230), font=font_sm)

    canvas.alpha_composite(overlay)


def draw_hud(canvas: Image.Image, summary: dict, rows: int, cols: int, font_title, font_sm) -> None:
    d = ImageDraw.Draw(canvas)
    cyan = (72, 230, 238, 255)
    dim = (118, 172, 184, 220)
    amber = (255, 194, 72, 255)

    x0, y0, x1, y1 = PAD_L, PAD_T, PAD_L + MAP_W, PAD_T + MAP_H
    d.rectangle([x0, y0, x1, y1], outline=(58, 185, 198, 180), width=2)
    b = 26
    for (cx, cy, dx, dy) in [
        (x0 - 8, y0 - 8, 1, 1),
        (x1 + 8, y0 - 8, -1, 1),
        (x0 - 8, y1 + 8, 1, -1),
        (x1 + 8, y1 + 8, -1, -1),
    ]:
        d.line([(cx, cy), (cx + dx * b, cy)], fill=cyan, width=3)
        d.line([(cx, cy), (cx, cy + dy * b)], fill=cyan, width=3)

    d.text((PAD_L, 28), "KEPLER-442b  //  ORBITAL GEOLOGICAL SURVEY", fill=cyan, font=font_title)
    d.text(
        (PAD_L, 64),
        "SECTOR MAP: FIRSTFALL COASTLINE   |   SOURCE: data/world/map.txt (EXACT 1:1)   |   DATUM: COHERENCE-0",
        fill=dim,
        font=font_sm,
    )
    d.text((x1 - 245, 36), "REV 03.0  •  MAP-LOCKED", fill=amber, font=font_sm)

    by = y1 + 38
    d.text(
        (PAD_L, by),
        f"GRID: {cols}x{rows}   "
        f"SOURCE CELLS: {summary.get('total_cells', '?')}   "
        f"RIVERS: {summary.get('river_count', '?')}   "
        f"FIRSTFALL: COASTAL BAY [0, 0]",
        fill=dim,
        font=font_sm,
    )
    d.text(
        (PAD_L, by + 26),
        "OVERLAY: BIOME HYPSOMETRY  +  TOPO CONTOURS  +  BATHYMETRY  +  SETTLEMENT MARKERS",
        fill=(90, 140, 152, 220),
        font=font_sm,
    )

    lx, ly, lw, lh = x1 - 360, by + 4, 240, 14
    d.text((lx, ly - 18), "ELEVATION RAMP (SEA -> PEAK)", fill=dim, font=font_sm)
    for i in range(lw):
        t = i / (lw - 1)
        stops = [0.0, 0.22, 0.48, 0.74, 1.0]
        r = int(np.interp(t, stops, [10, 24, 44, 78, 146]))
        g = int(np.interp(t, stops, [30, 56, 86, 122, 184]))
        bl = int(np.interp(t, stops, [48, 68, 96, 132, 194]))
        d.line([(lx + i, ly), (lx + i, ly + lh)], fill=(r, g, bl, 255))
    d.rectangle([lx, ly, lx + lw, ly + lh], outline=(90, 200, 210, 190), width=1)
    d.text((lx, ly + 20), "SEA", fill=dim, font=font_sm)
    d.text((lx + lw - 40, ly + 20), "PEAK", fill=dim, font=font_sm)

    cx, cy = x1 - 54, by + 24
    rad = 24
    d.ellipse([cx - rad, cy - rad, cx + rad, cy + rad], outline=(72, 230, 238, 180), width=1)
    d.polygon([(cx, cy - rad + 2), (cx - 5, cy + 4), (cx + 5, cy + 4)], fill=cyan)
    d.line([(cx - rad + 4, cy), (cx + rad - 4, cy)], fill=(72, 230, 238, 120), width=1)
    d.text((cx - 4, cy - rad - 18), "N", fill=cyan, font=font_sm)


def main() -> None:
    summary = json.loads((ROOT / "world_summary.json").read_text())
    rgb, coast, lines, (rows, cols) = build_base_terrain()

    map_img = Image.fromarray(rgb, mode="RGB").convert("RGBA")
    glow_layer = np.zeros((MAP_H, MAP_W, 4), dtype=np.uint8)
    glow_layer[coast] = [68, 238, 248, 175]
    glow_img = Image.fromarray(glow_layer, mode="RGBA").filter(ImageFilter.GaussianBlur(3.4))
    map_img.alpha_composite(glow_img)

    canvas = Image.new("RGBA", (CANVAS_W, CANVAS_H), (5, 11, 17, 255))
    canvas.paste(map_img, (PAD_L, PAD_T))

    font_title = load_font(30, bold=True)
    font_md = load_font(18, bold=True)
    font_sm = load_font(14, bold=False)

    draw_grid_and_scanlines(canvas, font_sm)
    draw_markers(canvas, lines, rows, cols, font_md, font_sm)
    draw_hud(canvas, summary, rows, cols, font_title, font_sm)

    canvas.convert("RGB").save(OUT_PATH, "PNG", optimize=True)
    print(f"Wrote {OUT_PATH} ({CANVAS_W}x{CANVAS_H})")


if __name__ == "__main__":
    main()
