"""Camera intrinsic/extrinsic extraction for Saier perspective guide alignment."""

from __future__ import annotations

from typing import Any


def _mat3_to_rows(mat) -> list[list[float]]:
    return [
        [float(mat[0][0]), float(mat[0][1]), float(mat[0][2])],
        [float(mat[1][0]), float(mat[1][1]), float(mat[1][2])],
        [float(mat[2][0]), float(mat[2][1]), float(mat[2][2])],
    ]


def find_active_view3d(context) -> tuple[Any | None, Any | None]:
    area = getattr(context, "area", None)
    if area is not None and area.type == "VIEW_3D":
        space = area.spaces.active
        region_3d = getattr(space, "region_3d", None)
        return space, region_3d

    screen = getattr(context, "screen", None)
    if screen is not None:
        for scr_area in screen.areas:
            if scr_area.type == "VIEW_3D":
                space = scr_area.spaces.active
                return space, getattr(space, "region_3d", None)
    return None, None


def extract_camera_payload(
    context,
    resolution: tuple[int, int],
    prefer_viewport: bool = True,
) -> dict[str, Any] | None:
    scene = context.scene
    space, region_3d = find_active_view3d(context)
    res_w = max(1, int(resolution[0]))
    res_h = max(1, int(resolution[1]))

    if (
        prefer_viewport
        and region_3d is not None
        and getattr(region_3d, "view_perspective", "") != "CAMERA"
    ):
        cam_world = region_3d.view_matrix.inverted()
        loc = cam_world.to_translation()
        rot3 = cam_world.to_3x3().normalized()
        lens = float(getattr(space, "lens", 50.0)) if space is not None else 50.0
        proj = "ORTHO" if region_3d.view_perspective == "ORTHO" else "PERSP"
        return {
            "focal_length_mm": max(4.0, lens),
            "sensor_width_mm": 36.0,
            "sensor_height_mm": 24.0,
            "location": [float(loc.x), float(loc.y), float(loc.z)],
            "rotation_matrix_3x3": _mat3_to_rows(rot3),
            "resolution": [res_w, res_h],
            "projection_type": proj,
        }

    cam_obj = getattr(scene, "camera", None)
    if cam_obj is None or getattr(cam_obj, "type", None) != "CAMERA":
        return None

    cam_data = cam_obj.data
    loc = cam_obj.matrix_world.to_translation()
    rot3 = cam_obj.matrix_world.to_3x3().normalized()
    return {
        "focal_length_mm": max(4.0, float(getattr(cam_data, "lens", 50.0))),
        "sensor_width_mm": max(1.0, float(getattr(cam_data, "sensor_width", 36.0))),
        "sensor_height_mm": max(1.0, float(getattr(cam_data, "sensor_height", 24.0))),
        "location": [float(loc.x), float(loc.y), float(loc.z)],
        "rotation_matrix_3x3": _mat3_to_rows(rot3),
        "resolution": [res_w, res_h],
        "projection_type": str(getattr(cam_data, "type", "PERSP")),
    }
