"""Procedural 3D print mockup & PBR metallic foil renderer for Blender 4.5 LTS / 5.x.

Can be imported under standard Python 3 (without ``bpy``) for unit testing pure
config parsing, geometry crease math, foil preset resolution, and engine
compatibility helpers.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from typing import Any

VALID_TEMPLATES = (
    "folded_card",
    "double_sided_card",
    "acrylic_stand",
    "round_badge",
    "heart_badge",
    "book_cover",
)
VALID_OUTPUT_MODES = ("turntable_mp4", "preview_png", "usdz_3d", "open_blender")
VALID_FOIL_FINISHES = ("gold", "silver", "rose_gold", "holographic")
VALID_PAPER_STOCKS = ("matte_art", "textured_cotton", "glossy_coated")

FOIL_PRESETS: dict[str, tuple[float, float, float, float]] = {
    # Slightly deeper warm gold for hot-stamped foil realism under PBR lighting.
    "gold": (0.88, 0.62, 0.14, 1.0),
    "silver": (0.82, 0.85, 0.89, 1.0),
    "rose_gold": (0.85, 0.48, 0.40, 1.0),
    "holographic": (0.95, 0.88, 0.72, 1.0),
}

PAPER_STOCK_PRESETS: dict[str, dict[str, float]] = {
    "matte_art": {"roughness": 0.74, "bump_strength": 0.03, "noise_scale": 140.0, "coat": 0.0},
    "textured_cotton": {"roughness": 0.86, "bump_strength": 0.10, "noise_scale": 210.0, "coat": 0.0},
    "glossy_coated": {"roughness": 0.26, "bump_strength": 0.015, "noise_scale": 180.0, "coat": 0.35},
}


def _clamp_float(value: Any, default: float, lo: float, hi: float) -> float:
    try:
        v = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(v):
        return default
    return max(lo, min(hi, v))


def _clamp_int(value: Any, default: int, lo: int, hi: int) -> int:
    try:
        v = int(round(float(value)))
    except (TypeError, ValueError):
        return default
    return max(lo, min(hi, v))


def _optional_path(value: Any) -> str | None:
    if not isinstance(value, str):
        return None
    stripped = value.strip()
    return stripped if stripped else None


def normalize_job_config(raw: dict[str, Any]) -> dict[str, Any]:
    """Validates and normalizes a raw JSON mockup render job configuration."""
    template = str(raw.get("template") or "folded_card").strip().lower()
    if template not in VALID_TEMPLATES:
        template = "folded_card"

    output_mode = str(raw.get("output_mode") or "turntable_mp4").strip().lower()
    if output_mode not in VALID_OUTPUT_MODES:
        output_mode = "turntable_mp4"

    foil_finish = str(raw.get("foil_finish") or "gold").strip().lower()
    if foil_finish not in VALID_FOIL_FINISHES:
        foil_finish = "gold"

    paper_stock = str(raw.get("paper_stock") or "matte_art").strip().lower()
    if paper_stock not in VALID_PAPER_STOCKS:
        paper_stock = "matte_art"

    front_color = _optional_path(raw.get("front_color"))
    output_path = _optional_path(raw.get("output_path"))
    if not front_color:
        raise ValueError("front_color path is required")
    if not output_path:
        raise ValueError("output_path is required")

    width = _clamp_int(raw.get("width"), 960, 128, 4096)
    height = _clamp_int(raw.get("height"), 720, 128, 4096)
    # H.264 / yuv420p requires even dimensions.
    if output_mode == "turntable_mp4":
        width = width - (width % 2)
        height = height - (height % 2)

    return {
        "template": template,
        "output_mode": output_mode,
        "output_path": output_path,
        "front_color": front_color,
        "back_color": _optional_path(raw.get("back_color")),
        "front_foil_mask": _optional_path(raw.get("front_foil_mask")),
        "back_foil_mask": _optional_path(raw.get("back_foil_mask")),
        "front_uv_mask": _optional_path(raw.get("front_uv_mask")),
        "back_uv_mask": _optional_path(raw.get("back_uv_mask")),
        "aspect_ratio": _clamp_float(raw.get("aspect_ratio"), 4.0 / 3.0, 0.25, 4.0),
        "foil_finish": foil_finish,
        "paper_stock": paper_stock,
        "fold_angle_deg": _clamp_float(raw.get("fold_angle_deg"), 24.0, 0.0, 150.0),
        "width": width,
        "height": height,
        "fps": _clamp_int(raw.get("fps"), 24, 12, 60),
        "duration_sec": _clamp_float(raw.get("duration_sec"), 7.0, 1.0, 12.0),
    }


def resolve_foil_color(foil_finish: str) -> tuple[float, float, float, float]:
    """Returns linear-ish RGBA base color preset for the requested foil finish."""
    return FOIL_PRESETS.get(foil_finish, FOIL_PRESETS["gold"])


def resolve_paper_stock(paper_stock: str) -> dict[str, float]:
    """Returns PBR roughness / bump / coat parameters for a paper stock preset."""
    return dict(PAPER_STOCK_PRESETS.get(paper_stock, PAPER_STOCK_PRESETS["matte_art"]))


def select_render_engine(available_engines: list[str] | tuple[str, ...]) -> str:
    """Picks the best available Blender engine across Blender 4.5 LTS and 5.x."""
    avail = set(available_engines)
    for candidate in ("BLENDER_EEVEE_NEXT", "BLENDER_EEVEE", "CYCLES"):
        if candidate in avail:
            return candidate
    if available_engines:
        return available_engines[0]
    return "BLENDER_EEVEE"


def configure_video_output_plan(has_media_type: bool) -> dict[str, str]:
    """Returns Blender image_settings mode attributes compatible with 4.5 LTS and 5.x."""
    if has_media_type:
        return {"media_type": "VIDEO"}
    return {"file_format": "FFMPEG"}


def compute_folded_sheet_profile(
    aspect_ratio: float,
    fold_angle_deg: float,
    cols_per_side: int = 12,
    spine_cols: int = 6,
    card_height: float = 1.0,
) -> dict[str, Any]:
    """Computes symmetric cross-section points (x, z, u, nx, nz) for a folded card.

    The crease runs vertically along ``x = 0`` with a smooth curved spine so
    grazing studio lights catch the fold realistically.
    """
    ar = _clamp_float(aspect_ratio, 4.0 / 3.0, 0.25, 4.0)
    angle_deg = _clamp_float(fold_angle_deg, 24.0, 0.0, 150.0)
    half_angle = math.radians(angle_deg * 0.5)
    total_width = card_height * ar
    half_width = total_width * 0.5

    # Curved spine arc fraction of total width.
    spine_half_len = total_width * 0.035 if angle_deg > 0.5 else 0.0
    flat_len = max(0.05 * total_width, half_width - spine_half_len)

    cos_a = math.cos(half_angle)
    sin_a = math.sin(half_angle)

    samples: list[tuple[float, float, float, float, float]] = []

    def _add_point(x: float, z: float, u: float, slope_angle: float) -> None:
        # Normal perpendicular to tangent (cos(slope), sin(slope)) pointing +Z when flat.
        nx = -math.sin(slope_angle)
        nz = math.cos(slope_angle)
        samples.append((x, z, max(0.0, min(1.0, u)), nx, nz))

    # Left spine anchor at crease edge.
    if spine_half_len > 0.0 and half_angle > 1e-4:
        radius = spine_half_len / half_angle
        left_spine_x = -radius * math.sin(half_angle)
        left_spine_z = radius * (1.0 - math.cos(half_angle))
    else:
        radius = 0.0
        left_spine_x = 0.0
        left_spine_z = 0.0

    # Left flat wing: slope angle is -half_angle (rises outward in +Z as x moves left).
    for i in range(cols_per_side):
        t = i / cols_per_side  # 0 at far left edge, approaching 1 at spine start
        dist = flat_len * (1.0 - t)
        x = left_spine_x - dist * cos_a
        z = left_spine_z + dist * sin_a
        u = ((1.0 - t) * 0.0) + (t * (flat_len / max(1e-6, total_width)))
        _add_point(x, z, u, -half_angle)

    # Smooth curved spine arc from -half_angle to +half_angle.
    if spine_half_len > 0.0 and half_angle > 1e-4:
        spine_u_start = flat_len / max(1e-6, total_width)
        spine_u_span = (2.0 * spine_half_len) / max(1e-6, total_width)
        for j in range(spine_cols + 1):
            s = j / spine_cols
            theta = -half_angle + (2.0 * half_angle) * s
            x = radius * math.sin(theta)
            z = radius * (1.0 - math.cos(theta))
            u = spine_u_start + spine_u_span * s
            _add_point(x, z, u, theta)
        right_spine_x = radius * math.sin(half_angle)
        right_spine_z = radius * (1.0 - math.cos(half_angle))
    else:
        _add_point(0.0, 0.0, 0.5, 0.0)
        right_spine_x = 0.0
        right_spine_z = 0.0

    # Right flat wing: slope angle is +half_angle (rises outward in +Z as x moves right).
    right_u_start = (flat_len + 2.0 * spine_half_len) / max(1e-6, total_width)
    for i in range(1, cols_per_side + 1):
        t = i / cols_per_side
        dist = flat_len * t
        x = right_spine_x + dist * cos_a
        z = right_spine_z + dist * sin_a
        u = right_u_start + (flat_len / max(1e-6, total_width)) * t
        _add_point(x, z, u, half_angle)

    return {
        "height": card_height,
        "width": total_width,
        "points": samples,
    }


def build_sheet_mesh_data(
    aspect_ratio: float,
    fold_angle_deg: float,
    thickness: float = 0.005,
    card_height: float = 1.0,
) -> dict[str, Any]:
    """Builds vertices, faces, material indices, and UVs for a double-sided sheet.

    Material slots:
      - ``0``: Front artwork (UV ``u`` left-to-right ``0..1``)
      - ``1``: Back artwork (UV ``u`` mirrored ``1 - u`` so back text reads correctly
               after flipping 180 degrees around the vertical Y axis)
      - ``2``: Paper/edge rim
    """
    profile = compute_folded_sheet_profile(
        aspect_ratio=aspect_ratio,
        fold_angle_deg=fold_angle_deg,
        card_height=card_height,
    )
    pts = profile["points"]
    n = len(pts)
    half_h = card_height * 0.5
    half_t = max(0.0005, thickness * 0.5)

    # Vertex layout:
    #   front bottom: 0..n-1,      front top: n..2n-1
    #   back  bottom: 2n..3n-1,    back  top: 3n..4n-1
    verts: list[tuple[float, float, float]] = []
    for y in (-half_h, half_h):
        for x, z, _u, nx, nz in pts:
            verts.append((x + nx * half_t, y, z + nz * half_t))
    for y in (-half_h, half_h):
        for x, z, _u, nx, nz in pts:
            verts.append((x - nx * half_t, y, z - nz * half_t))

    faces: list[tuple[int, int, int, int]] = []
    mat_indices: list[int] = []
    uvs: list[tuple[float, float]] = []

    def _push_face(
        v_quad: tuple[int, int, int, int],
        mat_idx: int,
        uv_quad: tuple[tuple[float, float], tuple[float, float], tuple[float, float], tuple[float, float]],
    ) -> None:
        faces.append(v_quad)
        mat_indices.append(mat_idx)
        uvs.extend(uv_quad)

    # Front (+normal) & back (-normal) strips.
    for i in range(n - 1):
        u0 = pts[i][2]
        u1 = pts[i + 1][2]
        fb0, fb1 = i, i + 1
        ft0, ft1 = n + i, n + i + 1
        _push_face(
            (fb0, fb1, ft1, ft0),
            0,
            ((u0, 0.0), (u1, 0.0), (u1, 1.0), (u0, 1.0)),
        )

        # Back face winds opposite so normal faces outward (-Z), UV u mirrored (1 - u).
        bb0, bb1 = 2 * n + i, 2 * n + i + 1
        bt0, bt1 = 3 * n + i, 3 * n + i + 1
        bu0, bu1 = 1.0 - u0, 1.0 - u1
        _push_face(
            (bb1, bb0, bt0, bt1),
            1,
            ((bu1, 0.0), (bu0, 0.0), (bu0, 1.0), (bu1, 1.0)),
        )

        # Top & bottom edge rims.
        _push_face(
            (ft0, ft1, bt1, bt0),
            2,
            ((u0, 0.0), (u1, 0.0), (u1, 1.0), (u0, 1.0)),
        )
        _push_face(
            (bb0, bb1, fb1, fb0),
            2,
            ((u0, 0.0), (u1, 0.0), (u1, 1.0), (u0, 1.0)),
        )

    # Left and right end caps.
    _push_face(
        (2 * n, 0, n, 3 * n),
        2,
        ((0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)),
    )
    last = n - 1
    _push_face(
        (last, 2 * n + last, 3 * n + last, n + last),
        2,
        ((0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)),
    )

    return {
        "vertices": verts,
        "faces": faces,
        "material_indices": mat_indices,
        "uvs": uvs,
        "width": profile["width"],
        "height": profile["height"],
    }


def _heart_outline_point(theta: float) -> tuple[float, float]:
    """Parametric smooth heart contour point (unnormalized)."""
    s = math.sin(theta)
    x = 16.0 * (s * s * s)
    y = (
        13.0 * math.cos(theta)
        - 5.0 * math.cos(2.0 * theta)
        - 2.0 * math.cos(3.0 * theta)
        - math.cos(4.0 * theta)
    )
    return (x, y)


def build_round_badge_mesh_data(
    segments: int = 48,
    rings: int = 10,
    dome_height: float = 0.075,
    rim_depth: float = 0.045,
    radius: float = 0.5,
) -> dict[str, Any]:
    """Builds vertices, faces, material indices, and UVs for a round tinplate badge.

    Material slots:
      - ``0``: Domed front artwork (circular UV centered at ``(0.5, 0.5)``)
      - ``1``: Brushed tinplate back shell
      - ``2``: Wrapped metallic rim wall
    """
    seg = max(16, int(segments))
    rng = max(3, int(rings))
    r_outer = max(0.1, float(radius))
    dome = max(0.01, float(dome_height))
    depth = max(0.01, float(rim_depth))

    verts: list[tuple[float, float, float]] = [(0.0, 0.0, dome)]
    ring_uvs: list[tuple[float, float]] = [(0.5, 0.5)]

    # Front dome concentric rings (ring 1..rng)
    for r_idx in range(1, rng + 1):
        t = r_idx / rng
        rad = r_outer * t
        # Smooth spherical cap dome tapering smoothly at the rolled rim.
        z = dome * math.cos(t * math.pi * 0.5)
        for s_idx in range(seg):
            theta = (2.0 * math.pi * s_idx) / seg
            x = rad * math.cos(theta)
            y = rad * math.sin(theta)
            verts.append((x, y, z))
            ring_uvs.append((0.5 + x / (2.0 * r_outer), 0.5 + y / (2.0 * r_outer)))

    # Rolled outer back rim lip ring
    rim_back_start = len(verts)
    for s_idx in range(seg):
        theta = (2.0 * math.pi * s_idx) / seg
        x = r_outer * 0.96 * math.cos(theta)
        y = r_outer * 0.96 * math.sin(theta)
        verts.append((x, y, -depth))
        ring_uvs.append((s_idx / seg, 0.0))

    # Recessed back shell ring & center
    back_inner_start = len(verts)
    for s_idx in range(seg):
        theta = (2.0 * math.pi * s_idx) / seg
        x = r_outer * 0.88 * math.cos(theta)
        y = r_outer * 0.88 * math.sin(theta)
        verts.append((x, y, -depth + 0.006))
        ring_uvs.append((0.5 + x / (2.0 * r_outer), 0.5 + y / (2.0 * r_outer)))
    back_center_idx = len(verts)
    verts.append((0.0, 0.0, -depth + 0.006))
    ring_uvs.append((0.5, 0.5))

    faces: list[tuple[int, ...]] = []
    mat_indices: list[int] = []
    uvs: list[tuple[float, float]] = []

    def _push(poly: tuple[int, ...], mat_idx: int, poly_uvs: list[tuple[float, float]]) -> None:
        faces.append(poly)
        mat_indices.append(mat_idx)
        uvs.extend(poly_uvs)

    # Center fan on front dome
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        a = 1 + s_idx
        b = 1 + n_idx
        _push((0, a, b), 0, [ring_uvs[0], ring_uvs[a], ring_uvs[b]])

    # Outer front dome quads
    for r_idx in range(1, rng):
        r0 = 1 + (r_idx - 1) * seg
        r1 = 1 + r_idx * seg
        for s_idx in range(seg):
            n_idx = (s_idx + 1) % seg
            a, b, c, d = r0 + s_idx, r1 + s_idx, r1 + n_idx, r0 + n_idx
            _push((a, b, c, d), 0, [ring_uvs[a], ring_uvs[b], ring_uvs[c], ring_uvs[d]])

    # Wrapped metallic rim wall from front outer ring to back rim ring
    front_outer = 1 + (rng - 1) * seg
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        fa, fb = front_outer + s_idx, front_outer + n_idx
        ba, bb = rim_back_start + s_idx, rim_back_start + n_idx
        u0 = s_idx / seg
        u1 = (s_idx + 1) / seg
        _push((fa, ba, bb, fb), 2, [(u0, 1.0), (u0, 0.0), (u1, 0.0), (u1, 1.0)])

    # Rim lip bevel to recessed metal back
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        oa, ob = rim_back_start + s_idx, rim_back_start + n_idx
        ia, ib = back_inner_start + s_idx, back_inner_start + n_idx
        _push((oa, ia, ib, ob), 2, [ring_uvs[oa], ring_uvs[ia], ring_uvs[ib], ring_uvs[ob]])

    # Flat brushed metal back shell (winding clockwise for -Z normal)
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        ia, ib = back_inner_start + s_idx, back_inner_start + n_idx
        _push(
            (back_center_idx, ib, ia),
            1,
            [ring_uvs[back_center_idx], ring_uvs[ib], ring_uvs[ia]],
        )

    diameter = r_outer * 2.0
    return {
        "vertices": verts,
        "faces": faces,
        "material_indices": mat_indices,
        "uvs": uvs,
        "width": diameter,
        "height": diameter,
    }


def build_heart_badge_mesh_data(
    segments: int = 72,
    rings: int = 8,
    dome_height: float = 0.065,
    rim_depth: float = 0.045,
) -> dict[str, Any]:
    """Builds vertices, faces, material indices, and UVs for a heart-shaped badge.

    Material slots:
      - ``0``: Domed front artwork
      - ``1``: Brushed tinplate back shell
      - ``2``: Extruded metallic rim wall
    """
    seg = max(24, int(segments))
    rng = max(3, int(rings))
    dome = max(0.01, float(dome_height))
    depth = max(0.01, float(rim_depth))

    raw_pts = [_heart_outline_point((2.0 * math.pi * i) / seg) for i in range(seg)]
    xs = [p[0] for p in raw_pts]
    ys = [p[1] for p in raw_pts]
    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    span_x = max(1e-6, max_x - min_x)
    span_y = max(1e-6, max_y - min_y)
    # Normalize height to 1.0 unit preserving authentic heart proportions (~57x52mm).
    scale = 1.0 / span_y
    cx = (min_x + max_x) * 0.5
    cy = (min_y + max_y) * 0.5
    outline = [((x - cx) * scale, (y - cy) * scale) for x, y in raw_pts]
    width = span_x * scale
    height = 1.0

    # Ensure counter-clockwise orientation so front normals point +Z.
    signed_area = 0.5 * sum(
        outline[i][0] * outline[(i + 1) % seg][1]
        - outline[(i + 1) % seg][0] * outline[i][1]
        for i in range(seg)
    )
    if signed_area < 0.0:
        outline.reverse()

    def _uv(x: float, y: float) -> tuple[float, float]:
        return (0.5 + x / max(1e-6, width), 0.5 + y / max(1e-6, height))

    verts: list[tuple[float, float, float]] = [(0.0, 0.0, dome)]
    vert_uvs: list[tuple[float, float]] = [_uv(0.0, 0.0)]

    for r_idx in range(1, rng + 1):
        t = r_idx / rng
        z = dome * math.cos(t * math.pi * 0.5)
        for ox, oy in outline:
            x = ox * t
            y = oy * t
            verts.append((x, y, z))
            vert_uvs.append(_uv(x, y))

    rim_back_start = len(verts)
    for ox, oy in outline:
        verts.append((ox * 0.985, oy * 0.985, -depth))
        vert_uvs.append(_uv(ox, oy))

    back_center_idx = len(verts)
    verts.append((0.0, 0.0, -depth))
    vert_uvs.append((0.5, 0.5))

    faces: list[tuple[int, ...]] = []
    mat_indices: list[int] = []
    uvs: list[tuple[float, float]] = []

    def _push(poly: tuple[int, ...], mat_idx: int, poly_uvs: list[tuple[float, float]]) -> None:
        faces.append(poly)
        mat_indices.append(mat_idx)
        uvs.extend(poly_uvs)

    # Center fan on front face
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        a = 1 + s_idx
        b = 1 + n_idx
        _push((0, a, b), 0, [vert_uvs[0], vert_uvs[a], vert_uvs[b]])

    # Concentric dome rings
    for r_idx in range(1, rng):
        r0 = 1 + (r_idx - 1) * seg
        r1 = 1 + r_idx * seg
        for s_idx in range(seg):
            n_idx = (s_idx + 1) % seg
            a, b, c, d = r0 + s_idx, r1 + s_idx, r1 + n_idx, r0 + n_idx
            _push((a, b, c, d), 0, [vert_uvs[a], vert_uvs[b], vert_uvs[c], vert_uvs[d]])

    # Extruded metal rim wall
    front_outer = 1 + (rng - 1) * seg
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        fa, fb = front_outer + s_idx, front_outer + n_idx
        ba, bb = rim_back_start + s_idx, rim_back_start + n_idx
        u0 = s_idx / seg
        u1 = (s_idx + 1) / seg
        _push((fa, ba, bb, fb), 2, [(u0, 1.0), (u0, 0.0), (u1, 0.0), (u1, 1.0)])

    # Flat metal back shell (clockwise for -Z normal)
    for s_idx in range(seg):
        n_idx = (s_idx + 1) % seg
        ba, bb = rim_back_start + s_idx, rim_back_start + n_idx
        _push((back_center_idx, bb, ba), 1, [vert_uvs[back_center_idx], vert_uvs[bb], vert_uvs[ba]])

    return {
        "vertices": verts,
        "faces": faces,
        "material_indices": mat_indices,
        "uvs": uvs,
        "width": width,
        "height": height,
    }


def build_book_cover_mesh_data(
    aspect_ratio: float = 1.45,
    spine_ratio: float = 0.055,
    card_height: float = 1.0,
    spine_segments: int = 8,
) -> dict[str, Any]:
    """Builds a wrapped book cover spread mesh (back + curved spine + front).

    The input artwork texture is treated as a full horizontal spread:
      ``[ back cover | spine | front cover ]`` mapped continuously in ``u = 0..1``
      on material slot ``0``. Material slot ``1`` is used for subtle inner edge
      caps.
    """
    ar = _clamp_float(aspect_ratio, 1.45, 0.8, 3.0)
    sp_ratio = _clamp_float(spine_ratio, 0.055, 0.015, 0.25)
    cover_h = max(0.2, float(card_height))
    spread_w = cover_h * ar
    spine_t = max(0.025, spread_w * sp_ratio)
    cover_w = max(0.25, (spread_w - spine_t) * 0.5)
    half_h = cover_h * 0.5
    half_w = cover_w * 0.5
    half_t = spine_t * 0.5
    sp_seg = max(3, int(spine_segments))

    back_u_end = cover_w / max(1e-6, spread_w)
    front_u_start = (cover_w + spine_t) / max(1e-6, spread_w)

    # Cross-section path along the cover wrap: back right edge -> spine -> front right edge.
    section: list[tuple[float, float, float]] = []
    # Back cover (from +half_w at u=0 to -half_w at u=back_u_end, facing -Z)
    section.append((half_w, -half_t, 0.0))
    section.append((-half_w, -half_t, back_u_end))
    # Curved spine along x = -half_w (bulges slightly toward -X)
    bulge = min(0.012, spine_t * 0.16)
    for j in range(1, sp_seg):
        t = j / sp_seg
        z = -half_t + spine_t * t
        x = -half_w - bulge * math.sin(t * math.pi)
        u = back_u_end + (front_u_start - back_u_end) * t
        section.append((x, z, u))
    # Front cover (from -half_w at u=front_u_start to +half_w at u=1, facing +Z)
    section.append((-half_w, half_t, front_u_start))
    section.append((half_w, half_t, 1.0))

    n = len(section)
    verts: list[tuple[float, float, float]] = []
    for y in (-half_h, half_h):
        for x, z, _u in section:
            verts.append((x, y, z))

    faces: list[tuple[int, ...]] = []
    mat_indices: list[int] = []
    uvs: list[tuple[float, float]] = []

    for i in range(n - 1):
        u0 = section[i][2]
        u1 = section[i + 1][2]
        b0, b1 = i, i + 1
        t0, t1 = n + i, n + i + 1
        faces.append((b0, b1, t1, t0))
        mat_indices.append(0)
        uvs.extend([(u0, 0.0), (u1, 0.0), (u1, 1.0), (u0, 1.0)])

    return {
        "vertices": verts,
        "faces": faces,
        "material_indices": mat_indices,
        "uvs": uvs,
        "width": cover_w,
        "height": cover_h,
        "spine_thickness": spine_t,
    }


def _hero_frame(config: dict[str, Any], total_frames: int) -> int:
    has_back_foil = bool(config.get("back_foil_mask"))
    has_front_foil = bool(config.get("front_foil_mask"))
    if has_back_foil and not has_front_foil:
        return max(1, min(total_frames, int(round(total_frames * 0.76))))
    return max(1, min(total_frames, int(round(total_frames * 0.22))))


def _parse_cli_args(argv: list[str]) -> argparse.Namespace:
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    parser = argparse.ArgumentParser(description="Saier Studio Blender 3D print mockup renderer")
    parser.add_argument("--config", required=True, help="Path to mockup render job JSON")
    return parser.parse_args(argv)


def _set_input_if_present(node: Any, names: tuple[str, ...], value: Any) -> bool:
    for name in names:
        sock = node.inputs.get(name)
        if sock is not None:
            sock.default_value = value
            return True
    return False


def _find_input(node: Any, names: tuple[str, ...]) -> Any:
    for name in names:
        sock = node.inputs.get(name)
        if sock is not None:
            return sock
    return None


def _build_card_face_material(
    bpy: Any,
    name: str,
    color_path: str | None,
    foil_mask_path: str | None,
    uv_mask_path: str | None,
    foil_finish: str,
    paper_stock: str,
    fallback_rgba: tuple[float, float, float, float] = (0.96, 0.95, 0.93, 1.0),
) -> Any:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    out.location = (760, 0)

    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (420, 0)
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    stock = resolve_paper_stock(paper_stock)
    _set_input_if_present(bsdf, ("Roughness",), stock["roughness"])
    _set_input_if_present(bsdf, ("Metallic",), 0.0)
    _set_input_if_present(bsdf, ("Specular IOR Level", "Specular"), 0.45)
    if stock["coat"] > 0.0:
        _set_input_if_present(bsdf, ("Coat Weight", "Clearcoat"), stock["coat"])
        _set_input_if_present(bsdf, ("Coat Roughness", "Clearcoat Roughness"), 0.14)

    tex_coord = nt.nodes.new("ShaderNodeTexCoord")
    tex_coord.location = (-960, 0)

    # Paper base color source.
    base_color_socket = None
    if color_path and os.path.isfile(color_path):
        col_tex = nt.nodes.new("ShaderNodeTexImage")
        col_tex.location = (-600, 260)
        col_tex.image = bpy.data.images.load(color_path, check_existing=True)
        col_tex.extension = "EXTEND"
        nt.links.new(tex_coord.outputs["UV"], col_tex.inputs["Vector"])
        base_color_socket = col_tex.outputs["Color"]

        # Blend artwork alpha cleanly over warm paper base.
        paper_mix = nt.nodes.new("ShaderNodeMix")
        paper_mix.data_type = "RGBA"
        paper_mix.location = (-280, 260)
        paper_mix.inputs[6].default_value = fallback_rgba
        nt.links.new(col_tex.outputs["Alpha"], paper_mix.inputs[0])
        nt.links.new(base_color_socket, paper_mix.inputs[7])
        base_color_socket = paper_mix.outputs[2]
    else:
        _set_input_if_present(bsdf, ("Base Color",), fallback_rgba)

    # Procedural fine paper grain bump.
    noise = nt.nodes.new("ShaderNodeTexNoise")
    noise.location = (-600, -460)
    noise.inputs["Scale"].default_value = stock["noise_scale"]
    noise.inputs["Detail"].default_value = 6.0
    noise.inputs["Roughness"].default_value = 0.6
    nt.links.new(tex_coord.outputs["UV"], noise.inputs["Vector"])

    paper_bump = nt.nodes.new("ShaderNodeBump")
    paper_bump.location = (-20, -420)
    paper_bump.inputs["Strength"].default_value = stock["bump_strength"]
    paper_bump.inputs["Distance"].default_value = 0.002
    nt.links.new(noise.outputs["Fac"], paper_bump.inputs["Height"])
    current_normal_out = paper_bump.outputs["Normal"]

    # Metallic foil stamping channel driven by foil_mask alpha.
    if foil_mask_path and os.path.isfile(foil_mask_path):
        foil_tex = nt.nodes.new("ShaderNodeTexImage")
        foil_tex.location = (-600, -40)
        foil_img = bpy.data.images.load(foil_mask_path, check_existing=True)
        try:
            foil_img.colorspace_settings.name = "Non-Color"
        except Exception:
            pass
        foil_tex.image = foil_img
        foil_tex.extension = "CLIP"
        nt.links.new(tex_coord.outputs["UV"], foil_tex.inputs["Vector"])
        foil_alpha = foil_tex.outputs["Alpha"]

        # Foil color (solid metal or view-dependent holographic rainbow ramp).
        if foil_finish == "holographic":
            lw = nt.nodes.new("ShaderNodeLayerWeight")
            lw.location = (-560, 520)
            lw.inputs["Blend"].default_value = 0.45
            ramp = nt.nodes.new("ShaderNodeValToRGB")
            ramp.location = (-300, 520)
            elts = ramp.color_ramp.elements
            elts[0].position = 0.0
            elts[0].color = (0.98, 0.84, 0.36, 1.0)
            elts[1].position = 1.0
            elts[1].color = (0.52, 0.46, 0.98, 1.0)
            mid1 = ramp.color_ramp.elements.new(0.35)
            mid1.color = (0.34, 0.92, 0.86, 1.0)
            mid2 = ramp.color_ramp.elements.new(0.70)
            mid2.color = (0.96, 0.45, 0.82, 1.0)
            nt.links.new(lw.outputs["Facing"], ramp.inputs["Fac"])
            foil_color_socket = ramp.outputs["Color"]
        else:
            foil_color_socket = None

        foil_col_mix = nt.nodes.new("ShaderNodeMix")
        foil_col_mix.data_type = "RGBA"
        foil_col_mix.location = (60, 220)
        nt.links.new(foil_alpha, foil_col_mix.inputs[0])
        if base_color_socket is not None:
            nt.links.new(base_color_socket, foil_col_mix.inputs[6])
        else:
            foil_col_mix.inputs[6].default_value = fallback_rgba
        if foil_color_socket is not None:
            nt.links.new(foil_color_socket, foil_col_mix.inputs[7])
        else:
            foil_col_mix.inputs[7].default_value = resolve_foil_color(foil_finish)
        nt.links.new(foil_col_mix.outputs[2], bsdf.inputs["Base Color"])

        # Metallic = foil_alpha
        nt.links.new(foil_alpha, bsdf.inputs["Metallic"])

        # Roughness: matte paper -> crisp glossy foil (0.10)
        rough_mix = nt.nodes.new("ShaderNodeMix")
        rough_mix.data_type = "FLOAT"
        rough_mix.location = (60, -20)
        rough_mix.inputs[2].default_value = stock["roughness"]
        rough_mix.inputs[3].default_value = 0.10
        nt.links.new(foil_alpha, rough_mix.inputs[0])
        nt.links.new(rough_mix.outputs[0], bsdf.inputs["Roughness"])

        # Slight raised foil stamp edge catching grazing light.
        foil_bump = nt.nodes.new("ShaderNodeBump")
        foil_bump.location = (190, -280)
        foil_bump.inputs["Strength"].default_value = 0.14
        foil_bump.inputs["Distance"].default_value = 0.003
        nt.links.new(foil_alpha, foil_bump.inputs["Height"])
        nt.links.new(current_normal_out, foil_bump.inputs["Normal"])
        current_normal_out = foil_bump.outputs["Normal"]
    elif base_color_socket is not None:
        nt.links.new(base_color_socket, bsdf.inputs["Base Color"])

    nt.links.new(current_normal_out, bsdf.inputs["Normal"])

    # Spot UV clearcoat channel driven by uv_mask alpha.
    if uv_mask_path and os.path.isfile(uv_mask_path):
        uv_tex = nt.nodes.new("ShaderNodeTexImage")
        uv_tex.location = (-600, -260)
        uv_img = bpy.data.images.load(uv_mask_path, check_existing=True)
        try:
            uv_img.colorspace_settings.name = "Non-Color"
        except Exception:
            pass
        uv_tex.image = uv_img
        uv_tex.extension = "CLIP"
        nt.links.new(tex_coord.outputs["UV"], uv_tex.inputs["Vector"])
        coat_sock = _find_input(bsdf, ("Coat Weight", "Clearcoat"))
        if coat_sock is not None:
            nt.links.new(uv_tex.outputs["Alpha"], coat_sock)
        _set_input_if_present(bsdf, ("Coat Roughness", "Clearcoat Roughness"), 0.04)

    return mat


def _build_edge_material(bpy: Any, paper_stock: str) -> Any:
    mat = bpy.data.materials.new(name="SaierPaperEdge")
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        stock = resolve_paper_stock(paper_stock)
        _set_input_if_present(bsdf, ("Base Color",), (0.94, 0.93, 0.90, 1.0))
        _set_input_if_present(bsdf, ("Roughness",), min(0.95, stock["roughness"] + 0.08))
    return mat


def _build_acrylic_material(bpy: Any) -> Any:
    mat = bpy.data.materials.new(name="SaierAcrylicBlock")
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        _set_input_if_present(bsdf, ("Base Color",), (0.96, 0.98, 1.0, 1.0))
        _set_input_if_present(bsdf, ("Roughness",), 0.04)
        _set_input_if_present(bsdf, ("IOR",), 1.49)
        _set_input_if_present(bsdf, ("Transmission Weight", "Transmission"), 0.92)
        _set_input_if_present(bsdf, ("Coat Weight", "Clearcoat"), 0.8)
        _set_input_if_present(bsdf, ("Coat Roughness", "Clearcoat Roughness"), 0.02)
    return mat


def _build_tinplate_metal_material(bpy: Any) -> Any:
    mat = bpy.data.materials.new(name="SaierTinplateMetal")
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is not None:
        _set_input_if_present(bsdf, ("Base Color",), (0.83, 0.85, 0.89, 1.0))
        _set_input_if_present(bsdf, ("Metallic",), 0.95)
        _set_input_if_present(bsdf, ("Anisotropic IOR Level", "Anisotropic"), 0.48)
        _set_input_if_present(bsdf, ("Coat Weight", "Clearcoat"), 0.18)
        _set_input_if_present(bsdf, ("Coat Roughness", "Clearcoat Roughness"), 0.085)

        # Generated coordinates keep the rolled edge and unwrapped shell on
        # the same brushing axis, even where the mesh has no artwork UVs.
        nt = mat.node_tree
        coord = nt.nodes.new("ShaderNodeTexCoord")
        coord.location = (-1120, 0)
        grain = nt.nodes.new("ShaderNodeVectorMath")
        grain.location = (-910, 0)
        grain.operation = "MULTIPLY"
        grain.inputs[1].default_value = (0.045, 1.0, 0.16)
        nt.links.new(coord.outputs["Generated"], grain.inputs[0])
        noise = nt.nodes.new("ShaderNodeTexNoise")
        noise.location = (-700, 0)
        noise.inputs["Scale"].default_value = 420.0
        noise.inputs["Detail"].default_value = 2.0
        nt.links.new(grain.outputs[0], noise.inputs["Vector"])
        rough = nt.nodes.new("ShaderNodeMapRange")
        rough.location = (-430, 180)
        rough.inputs["To Min"].default_value = 0.15
        rough.inputs["To Max"].default_value = 0.32
        nt.links.new(noise.outputs["Fac"], rough.inputs["Value"])
        nt.links.new(rough.outputs[0], bsdf.inputs["Roughness"])
        bump = nt.nodes.new("ShaderNodeBump")
        bump.location = (-420, -140)
        bump.inputs["Strength"].default_value = 0.12
        bump.inputs["Distance"].default_value = 0.000035
        nt.links.new(noise.outputs["Fac"], bump.inputs["Height"])
        nt.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def _build_badge_face_material(bpy: Any, base_mat: Any) -> Any:
    """Adds a crisp glossy film coat over artwork for tinplate badges."""
    bsdf = base_mat.node_tree.nodes.get("Principled BSDF")
    if bsdf is None:
        for node in base_mat.node_tree.nodes:
            if node.type == "BSDF_PRINCIPLED":
                bsdf = node
                break
    if bsdf is not None:
        _set_input_if_present(bsdf, ("Roughness",), 0.26)
        _set_input_if_present(bsdf, ("Specular IOR Level", "Specular"), 0.38)
        _set_input_if_present(bsdf, ("Coat Weight", "Clearcoat"), 0.96)
        _set_input_if_present(bsdf, ("Coat IOR",), 1.52)
        _set_input_if_present(bsdf, ("Coat Roughness", "Clearcoat Roughness"), 0.035)

        # A shallow radial crown on the film alone preserves the ink bump
        # and the existing foil and spot-UV socket links underneath.
        coat_normal = _find_input(bsdf, ("Coat Normal", "Clearcoat Normal"))
        if coat_normal is not None and not coat_normal.is_linked:
            nt = base_mat.node_tree
            coord = nt.nodes.new("ShaderNodeTexCoord")
            coord.location = (-940, -810)
            radial = nt.nodes.new("ShaderNodeVectorMath")
            radial.location = (-660, -810)
            radial.operation = "DISTANCE"
            radial.inputs[1].default_value = (0.5, 0.5, 0.0)
            nt.links.new(coord.outputs["UV"], radial.inputs[0])
            crown = nt.nodes.new("ShaderNodeMath")
            crown.location = (-400, -810)
            crown.operation = "MULTIPLY"
            for socket in crown.inputs[:2]:
                nt.links.new(radial.outputs["Value"], socket)
            bump = nt.nodes.new("ShaderNodeBump")
            bump.location = (-120, -810)
            bump.invert = True
            bump.inputs["Strength"].default_value = 0.32
            bump.inputs["Distance"].default_value = 0.001
            nt.links.new(crown.outputs[0], bump.inputs["Height"])
            nt.links.new(bump.outputs["Normal"], coat_normal)
    return base_mat


def _build_page_block_material(bpy: Any) -> Any:
    mat = bpy.data.materials.new(name="SaierBookPages")
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = nt.nodes.get("Principled BSDF")
    if bsdf is not None:
        _set_input_if_present(bsdf, ("Base Color",), (0.95, 0.93, 0.88, 1.0))
        _set_input_if_present(bsdf, ("Roughness",), 0.88)
        tc = nt.nodes.new("ShaderNodeTexCoord")
        tc.location = (-520, -180)
        wave = nt.nodes.new("ShaderNodeTexWave")
        wave.location = (-300, -180)
        wave.wave_type = "BANDS"
        wave.bands_direction = "Z"
        wave.inputs["Scale"].default_value = 95.0
        wave.inputs["Distortion"].default_value = 0.6
        nt.links.new(tc.outputs["Object"], wave.inputs["Vector"])
        bump = nt.nodes.new("ShaderNodeBump")
        bump.location = (-60, -180)
        bump.inputs["Strength"].default_value = 0.14
        bump.inputs["Distance"].default_value = 0.002
        nt.links.new(wave.outputs["Fac"], bump.inputs["Height"])
        nt.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def _create_mesh_object(
    bpy: Any,
    name: str,
    data: dict[str, Any],
    materials: list[Any],
    smooth_slots: tuple[int, ...] = (0, 1, 2),
) -> tuple[Any, float, float]:
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(data["vertices"], [], data["faces"])
    mesh.update()

    uv_layer = mesh.uv_layers.new(name="UVMap")
    uvs = data["uvs"]
    for idx, poly in enumerate(mesh.polygons):
        poly.material_index = data["material_indices"][idx]
        poly.use_smooth = poly.material_index in smooth_slots
        for loop_idx in poly.loop_indices:
            uv_layer.data[loop_idx].uv = uvs[loop_idx]

    obj = bpy.data.objects.new(name, mesh)
    for mat in materials:
        obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj, float(data["width"]), float(data["height"])


def _create_sheet_object(
    bpy: Any,
    name: str,
    aspect_ratio: float,
    fold_angle_deg: float,
    thickness: float,
    materials: list[Any],
) -> tuple[Any, float, float]:
    data = build_sheet_mesh_data(
        aspect_ratio=aspect_ratio,
        fold_angle_deg=fold_angle_deg,
        thickness=thickness,
        card_height=1.0,
    )
    return _create_mesh_object(bpy, name, data, materials, smooth_slots=(0, 1))


def _build_mockup_geometry(
    bpy: Any,
    config: dict[str, Any],
    front_mat: Any,
    back_mat: Any,
    edge_mat: Any,
) -> tuple[Any, float, float]:
    rig = bpy.data.objects.new("SaierMockupRig", None)
    bpy.context.scene.collection.objects.link(rig)

    template = config["template"]
    ar = config["aspect_ratio"]
    if template == "folded_card":
        card, w, h = _create_sheet_object(
            bpy,
            "SaierFoldedCard",
            aspect_ratio=ar,
            fold_angle_deg=config["fold_angle_deg"],
            thickness=0.005,
            materials=[front_mat, back_mat, edge_mat],
        )
        card.parent = rig
        return rig, w, h

    if template == "double_sided_card":
        card, w, h = _create_sheet_object(
            bpy,
            "SaierDoubleSidedCard",
            aspect_ratio=ar,
            fold_angle_deg=0.0,
            thickness=0.006,
            materials=[front_mat, back_mat, edge_mat],
        )
        card.parent = rig
        return rig, w, h

    if template == "round_badge":
        metal_mat = _build_tinplate_metal_material(bpy)
        badge_front = _build_badge_face_material(bpy, front_mat)
        badge_data = build_round_badge_mesh_data()
        badge, w, h = _create_mesh_object(
            bpy,
            "SaierRoundBadge",
            badge_data,
            materials=[badge_front, metal_mat, metal_mat],
            smooth_slots=(0, 2),
        )
        badge.parent = rig
        return rig, w, h

    if template == "heart_badge":
        metal_mat = _build_tinplate_metal_material(bpy)
        badge_front = _build_badge_face_material(bpy, front_mat)
        badge_data = build_heart_badge_mesh_data()
        badge, w, h = _create_mesh_object(
            bpy,
            "SaierHeartBadge",
            badge_data,
            materials=[badge_front, metal_mat, metal_mat],
            smooth_slots=(0, 2),
        )
        badge.parent = rig
        return rig, w, h

    if template == "book_cover":
        book_data = build_book_cover_mesh_data(aspect_ratio=max(1.15, ar))
        cover, w, h = _create_mesh_object(
            bpy,
            "SaierBookCover",
            book_data,
            materials=[front_mat, edge_mat],
            smooth_slots=(0,),
        )
        cover.parent = rig

        spine_t = float(book_data["spine_thickness"])
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(-0.004, 0.0, 0.0))
        pages = bpy.context.active_object
        pages.name = "SaierBookPages"
        pages.scale = (max(0.1, w - 0.012), max(0.1, h - 0.016), max(0.016, spine_t - 0.008))
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        pages.data.materials.append(_build_page_block_material(bpy))
        pages.parent = rig
        return rig, w, h

    # acrylic_stand: thick beveled clear acrylic block + laminated art planes
    acrylic_thickness = 0.048
    card_w = ar
    card_h = 1.0
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.0))
    block = bpy.context.active_object
    block.name = "SaierAcrylicSlab"
    block.scale = (card_w + 0.06, card_h + 0.06, acrylic_thickness)
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    bevel = block.modifiers.new(name="Bevel", type="BEVEL")
    bevel.width = 0.008
    bevel.segments = 3
    block.data.materials.append(_build_acrylic_material(bpy))
    block.parent = rig

    art_sheet, w, h = _create_sheet_object(
        bpy,
        "SaierAcrylicArtwork",
        aspect_ratio=ar,
        fold_angle_deg=0.0,
        thickness=0.003,
        materials=[front_mat, back_mat, edge_mat],
    )
    art_sheet.parent = rig
    return rig, w + 0.06, h + 0.06


def _setup_studio_lighting_and_camera(bpy: Any, scene: Any, span_w: float, span_h: float) -> Any:
    world = bpy.data.worlds.new("SaierStudioWorld")
    scene.world = world
    world.use_nodes = True
    nt = world.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputWorld")
    out.location = (600, 0)

    # Light neutral background strictly for camera rays; high-contrast studio
    # reflection gradient for glossy/metallic rays so gold foil gleams crisply.
    mix_shader = nt.nodes.new("ShaderNodeMixShader")
    mix_shader.location = (380, 0)
    nt.links.new(mix_shader.outputs["Shader"], out.inputs["Surface"])

    lp = nt.nodes.new("ShaderNodeLightPath")
    lp.location = (120, 220)
    nt.links.new(lp.outputs["Is Camera Ray"], mix_shader.inputs["Fac"])

    cam_bg = nt.nodes.new("ShaderNodeBackground")
    cam_bg.location = (120, -140)
    cam_bg.inputs["Color"].default_value = (0.84, 0.85, 0.87, 1.0)
    cam_bg.inputs["Strength"].default_value = 0.95
    nt.links.new(cam_bg.outputs["Background"], mix_shader.inputs[2])

    env_bg = nt.nodes.new("ShaderNodeBackground")
    env_bg.location = (120, 40)
    env_bg.inputs["Strength"].default_value = 0.85
    nt.links.new(env_bg.outputs["Background"], mix_shader.inputs[1])

    tc = nt.nodes.new("ShaderNodeTexCoord")
    tc.location = (-680, 40)
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    sep.location = (-460, 40)
    nt.links.new(tc.outputs["Generated"], sep.inputs["Vector"])

    # Dark/warm bands alternating with bright softbox peaks give convincing foil gleam.
    env_ramp = nt.nodes.new("ShaderNodeValToRGB")
    env_ramp.location = (-220, 40)
    elts = env_ramp.color_ramp.elements
    elts[0].position = 0.0
    elts[0].color = (0.10, 0.11, 0.14, 1.0)
    elts[1].position = 1.0
    elts[1].color = (0.95, 0.93, 0.88, 1.0)
    s1 = env_ramp.color_ramp.elements.new(0.32)
    s1.color = (0.18, 0.16, 0.14, 1.0)
    s2 = env_ramp.color_ramp.elements.new(0.55)
    s2.color = (1.0, 0.96, 0.86, 1.0)
    s3 = env_ramp.color_ramp.elements.new(0.76)
    s3.color = (0.16, 0.18, 0.22, 1.0)
    nt.links.new(sep.outputs["X"], env_ramp.inputs["Fac"])
    nt.links.new(env_ramp.outputs["Color"], env_bg.inputs["Color"])

    def _add_area_light(
        name: str,
        location: tuple[float, float, float],
        target: tuple[float, float, float],
        energy: float,
        size: float,
        color: tuple[float, float, float],
    ) -> Any:
        data = bpy.data.lights.new(name=name, type="AREA")
        data.energy = energy
        data.size = size
        data.color = color
        obj = bpy.data.objects.new(name, data)
        obj.location = location
        scene.collection.objects.link(obj)
        from mathutils import Vector

        direction = Vector(target) - obj.location
        obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        return obj

    # Balanced 3-point soft studio lighting (rich pastel paper + vivid metallic foil sweep).
    _add_area_light("SaierKeyLight", (-2.2, -1.6, 3.0), (0.0, 0.0, 0.0), 42.0, 2.2, (1.0, 0.98, 0.95))
    _add_area_light("SaierFoilSweepLight", (1.6, 0.9, 2.1), (0.0, 0.0, 0.0), 78.0, 0.85, (1.0, 0.93, 0.78))
    _add_area_light("SaierFillLight", (0.2, -2.5, -2.4), (0.0, 0.0, 0.0), 26.0, 2.8, (0.90, 0.94, 1.0))

    cam_data = bpy.data.cameras.new("SaierMockupCamera")
    cam_data.lens = 50.0
    cam_obj = bpy.data.objects.new("SaierMockupCamera", cam_data)
    scene.collection.objects.link(cam_obj)
    dist = max(2.15, max(span_w, span_h) * 2.05)
    from mathutils import Vector

    cam_obj.location = (0.0, -dist * 0.24, dist)
    direction = Vector((0.0, 0.0, 0.0)) - cam_obj.location
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam_obj
    return cam_obj


def _keyframe_turntable_animation(
    rig: Any,
    scene: Any,
    fps: int,
    duration_sec: float,
    has_back: bool,
) -> int:
    total_frames = max(12, int(round(fps * duration_sec)))
    scene.render.fps = fps
    scene.frame_start = 1
    scene.frame_end = total_frames

    def _kf(frame: int, rx_deg: float, ry_deg: float, rz_deg: float) -> None:
        rig.rotation_euler = (math.radians(rx_deg), math.radians(ry_deg), math.radians(rz_deg))
        rig.keyframe_insert(data_path="rotation_euler", frame=max(1, min(total_frames, frame)))

    if has_back:
        _kf(1, 14.0, -24.0, -4.0)
        _kf(int(round(total_frames * 0.20)), -6.0, 10.0, 2.0)
        _kf(int(round(total_frames * 0.40)), 12.0, 28.0, 5.0)
        _kf(int(round(total_frames * 0.56)), 10.0, 162.0, -4.0)
        _kf(int(round(total_frames * 0.76)), -8.0, 192.0, 3.0)
        _kf(total_frames, 8.0, 206.0, -2.0)
    else:
        _kf(1, 14.0, -26.0, -4.0)
        _kf(int(round(total_frames * 0.30)), -8.0, 8.0, 2.0)
        _kf(int(round(total_frames * 0.62)), 12.0, 26.0, 4.0)
        _kf(total_frames, 14.0, -26.0, -4.0)

    # Set smooth Bezier easing where available.
    anim = getattr(rig, "animation_data", None)
    action = getattr(anim, "action", None)
    fcurves = getattr(action, "fcurves", None)
    if fcurves is not None:
        for fc in fcurves:
            for kp in fc.keyframe_points:
                kp.interpolation = "BEZIER"
    return total_frames


def _configure_render_engine(bpy: Any, scene: Any, config: dict[str, Any]) -> None:
    enum_items = bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items
    engine = select_render_engine([item.identifier for item in enum_items])
    scene.render.engine = engine

    samples = 48 if config["output_mode"] == "preview_png" else 24
    if engine in ("BLENDER_EEVEE_NEXT", "BLENDER_EEVEE") and hasattr(scene, "eevee"):
        if hasattr(scene.eevee, "taa_render_samples"):
            scene.eevee.taa_render_samples = samples
    elif engine == "CYCLES" and hasattr(scene, "cycles"):
        scene.cycles.samples = samples
        if hasattr(scene.cycles, "use_denoising"):
            scene.cycles.use_denoising = True

    scene.render.resolution_x = config["width"]
    scene.render.resolution_y = config["height"]
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    scene.render.use_file_extension = False

    if hasattr(scene, "view_settings"):
        try:
            scene.view_settings.view_transform = "Standard"
            scene.view_settings.exposure = 0.10
        except Exception:
            pass


def run_blender_job(config: dict[str, Any]) -> str:
    """Executes the full Blender 3D mockup scene setup and render/export job."""
    import bpy  # noqa: PLC0415

    # Reset cleanly to an empty scene.
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene

    front_mat = _build_card_face_material(
        bpy,
        name="SaierMockupFront",
        color_path=config["front_color"],
        foil_mask_path=config["front_foil_mask"],
        uv_mask_path=config["front_uv_mask"],
        foil_finish=config["foil_finish"],
        paper_stock=config["paper_stock"],
    )
    back_mat = _build_card_face_material(
        bpy,
        name="SaierMockupBack",
        color_path=config["back_color"],
        foil_mask_path=config["back_foil_mask"],
        uv_mask_path=config["back_uv_mask"],
        foil_finish=config["foil_finish"],
        paper_stock=config["paper_stock"],
    )
    edge_mat = _build_edge_material(bpy, config["paper_stock"])

    rig, span_w, span_h = _build_mockup_geometry(bpy, config, front_mat, back_mat, edge_mat)
    _setup_studio_lighting_and_camera(bpy, scene, span_w, span_h)

    has_back = bool(config["back_color"] or config["back_foil_mask"] or config["back_uv_mask"])
    total_frames = _keyframe_turntable_animation(
        rig,
        scene,
        fps=config["fps"],
        duration_sec=config["duration_sec"],
        has_back=has_back,
    )
    _configure_render_engine(bpy, scene, config)

    output_path = os.path.abspath(config["output_path"])
    os.makedirs(os.path.dirname(output_path), exist_ok=True)
    mode = config["output_mode"]

    if mode == "preview_png":
        img_settings = scene.render.image_settings
        if hasattr(img_settings, "media_type"):
            img_settings.media_type = "IMAGE"
        img_settings.file_format = "PNG"
        img_settings.color_mode = "RGBA"
        scene.frame_set(_hero_frame(config, total_frames))
        scene.render.filepath = output_path
        bpy.ops.render.render(write_still=True)
    elif mode == "turntable_mp4":
        img_settings = scene.render.image_settings
        mode_plan = configure_video_output_plan(hasattr(img_settings, "media_type"))
        for attr, val in mode_plan.items():
            setattr(img_settings, attr, val)
        scene.render.ffmpeg.format = "MPEG4"
        scene.render.ffmpeg.codec = "H264"
        scene.render.ffmpeg.constant_rate_factor = "MEDIUM"
        scene.render.ffmpeg.ffmpeg_preset = "GOOD"
        if hasattr(scene.render.ffmpeg, "audio_codec"):
            scene.render.ffmpeg.audio_codec = "NONE"
        scene.render.filepath = output_path
        bpy.ops.render.render(animation=True)
    elif mode == "usdz_3d":
        scene.frame_set(_hero_frame(config, total_frames))
        try:
            bpy.ops.file.pack_all()
        except Exception:
            pass
        try:
            bpy.ops.wm.usd_export(
                filepath=output_path,
                export_materials=True,
                export_textures=True,
            )
        except TypeError:
            bpy.ops.wm.usd_export(filepath=output_path)
    elif mode == "open_blender":
        scene.frame_set(_hero_frame(config, total_frames))
        try:
            bpy.ops.file.pack_all()
        except Exception:
            pass
        bpy.ops.wm.save_as_mainfile(filepath=output_path)
    else:
        raise ValueError(f"unsupported output_mode: {mode}")

    if not os.path.isfile(output_path) or os.path.getsize(output_path) == 0:
        raise RuntimeError(f"expected output file was not created: {output_path}")

    print(f"SAIER_MOCKUP_OK:{output_path}")
    return output_path


def main(argv: list[str] | None = None) -> int:
    args = _parse_cli_args(sys.argv if argv is None else argv)
    with open(args.config, "r", encoding="utf-8") as fh:
        raw = json.load(fh)
    config = normalize_job_config(raw)
    run_blender_job(config)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
