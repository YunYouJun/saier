"""Multi-pass rendering and bidirectional canvas import helpers for Blender 4.5 / 5.2 LTS+."""

from __future__ import annotations

import base64
import math
import os
import tempfile
from typing import Any

import bpy
from mathutils import Vector

from .camera_sync import find_active_view3d


def available_render_engines(scene) -> list[str]:
    prop = scene.render.bl_rna.properties.get("engine")
    if prop is None:
        return []
    return [item.identifier for item in prop.enum_items]


def resolve_fast_engine(scene, prefer_workbench: bool = True) -> str:
    engines = available_render_engines(scene)
    candidates = (
        ["BLENDER_WORKBENCH", "BLENDER_EEVEE_NEXT", "BLENDER_EEVEE", "CYCLES"]
        if prefer_workbench
        else ["BLENDER_EEVEE_NEXT", "BLENDER_EEVEE", "BLENDER_WORKBENCH", "CYCLES"]
    )
    for eng in candidates:
        if eng in engines:
            return eng
    return scene.render.engine


def compute_scaled_resolution(scene, max_dim: int) -> tuple[int, int]:
    src_w = max(1, int(scene.render.resolution_x))
    src_h = max(1, int(scene.render.resolution_y))
    cap = max(128, int(max_dim))
    if max(src_w, src_h) <= cap:
        return src_w, src_h
    scale = cap / float(max(src_w, src_h))
    return max(64, int(round(src_w * scale))), max(64, int(round(src_h * scale)))


def _view3d_override_context(context) -> dict[str, Any]:
    area = getattr(context, "area", None)
    if area is not None and area.type == "VIEW_3D":
        return {}
    screen = getattr(context, "screen", None)
    if screen is not None:
        for scr_area in screen.areas:
            if scr_area.type == "VIEW_3D":
                for region in scr_area.regions:
                    if region.type == "WINDOW":
                        return {"area": scr_area, "region": region}
                return {"area": scr_area}
    return {}


def _render_to_png_base64(
    context,
    scene,
    use_opengl: bool,
    res_w: int,
    res_h: int,
) -> str:
    fd, tmp_path = tempfile.mkstemp(prefix="saier_pass_", suffix=".png")
    os.close(fd)

    render = scene.render
    prev_filepath = render.filepath
    prev_format = render.image_settings.file_format
    prev_color_mode = render.image_settings.color_mode
    prev_rx = render.resolution_x
    prev_ry = render.resolution_y
    prev_pct = render.resolution_percentage

    try:
        render.filepath = tmp_path
        render.image_settings.file_format = "PNG"
        render.image_settings.color_mode = "RGBA"
        render.resolution_x = res_w
        render.resolution_y = res_h
        render.resolution_percentage = 100

        ran_opengl = False
        if use_opengl and not bpy.app.background:
            override = _view3d_override_context(context)
            with context.temp_override(**override):
                if bpy.ops.render.opengl.poll():
                    bpy.ops.render.opengl(write_still=True)
                    ran_opengl = True

        if not ran_opengl:
            if scene.camera is None:
                raise RuntimeError("Scene has no active Camera for headless render fallback")
            bpy.ops.render.render(write_still=True)

        with open(tmp_path, "rb") as f:
            return base64.b64encode(f.read()).decode("ascii")
    finally:
        render.filepath = prev_filepath
        render.image_settings.file_format = prev_format
        render.image_settings.color_mode = prev_color_mode
        render.resolution_x = prev_rx
        render.resolution_y = prev_ry
        render.resolution_percentage = prev_pct
        if os.path.exists(tmp_path):
            try:
                os.remove(tmp_path)
            except OSError:
                pass


def capture_passes(
    context,
    capture_mode: str,
    max_dim: int,
    include_shaded: bool,
    include_lineart: bool,
) -> tuple[list[dict[str, Any]], tuple[int, int]]:
    scene = context.scene
    res_w, res_h = compute_scaled_resolution(scene, max_dim)
    use_opengl = capture_mode == "VIEWPORT" and not bpy.app.background
    passes: list[dict[str, Any]] = []

    if include_shaded:
        b64 = _render_to_png_base64(context, scene, use_opengl=use_opengl, res_w=res_w, res_h=res_h)
        passes.append(
            {
                "kind": "shaded",
                "png_base64": b64,
                "auto_white_to_alpha": False,
                "opacity": 0.85,
                "blend_mode": "Normal",
            }
        )

    if include_lineart:
        render = scene.render
        prev_engine = render.engine
        prev_freestyle = render.use_freestyle
        prev_transparent = render.film_transparent
        prev_line_thickness = render.line_thickness
        prev_shading_light = getattr(scene.display.shading, "light", None)
        prev_shading_color = getattr(scene.display.shading, "color_type", None)
        prev_single_color = getattr(scene.display.shading, "single_color", None)
        prev_bg_type = getattr(scene.display.shading, "background_type", None)
        prev_bg_color = getattr(scene.display.shading, "background_color", None)

        try:
            if scene.camera is not None:
                render.engine = resolve_fast_engine(scene, prefer_workbench=True)
                render.use_freestyle = True
                render.film_transparent = False
                render.line_thickness = max(1.0, float(prev_line_thickness))
                if prev_shading_light is not None:
                    scene.display.shading.light = "FLAT"
                if prev_shading_color is not None:
                    scene.display.shading.color_type = "SINGLE"
                if prev_single_color is not None:
                    scene.display.shading.single_color = (1.0, 1.0, 1.0)
                if prev_bg_type is not None:
                    scene.display.shading.background_type = "VIEWPORT"
                if prev_bg_color is not None:
                    scene.display.shading.background_color = (1.0, 1.0, 1.0)

                line_b64 = _render_to_png_base64(
                    context, scene, use_opengl=False, res_w=res_w, res_h=res_h
                )
            else:
                line_b64 = _render_to_png_base64(
                    context, scene, use_opengl=True, res_w=res_w, res_h=res_h
                )

            passes.append(
                {
                    "kind": "lineart",
                    "png_base64": line_b64,
                    "auto_white_to_alpha": True,
                    "opacity": 1.0,
                    "blend_mode": "Multiply",
                }
            )
        finally:
            render.engine = prev_engine
            render.use_freestyle = prev_freestyle
            render.film_transparent = prev_transparent
            render.line_thickness = prev_line_thickness
            if prev_shading_light is not None:
                scene.display.shading.light = prev_shading_light
            if prev_shading_color is not None:
                scene.display.shading.color_type = prev_shading_color
            if prev_single_color is not None:
                scene.display.shading.single_color = prev_single_color
            if prev_bg_type is not None:
                scene.display.shading.background_type = prev_bg_type
            if prev_bg_color is not None:
                scene.display.shading.background_color = prev_bg_color

    return passes, (res_w, res_h)


def load_pulled_image(png_bytes: bytes, image_name: str = "SaierCanvas.png"):
    cache_path = os.path.join(tempfile.gettempdir(), f"saier_studio_{image_name}")
    with open(cache_path, "wb") as f:
        f.write(png_bytes)

    existing = bpy.data.images.get(image_name)
    if existing is not None:
        if existing.packed_file is not None:
            existing.unpack(method="REMOVE")
        existing.filepath = cache_path
        existing.reload()
        img = existing
    else:
        img = bpy.data.images.load(cache_path)
        img.name = image_name

    img.pack()
    return img


def apply_as_camera_background(context, png_bytes: bytes) -> str:
    cam_obj = context.scene.camera
    if cam_obj is None or cam_obj.type != "CAMERA":
        raise RuntimeError("No active scene Camera found for Background Image")
    img = load_pulled_image(png_bytes)
    cam_data = cam_obj.data
    cam_data.show_background_images = True

    bg_slot = None
    for bg in cam_data.background_images:
        if bg.image is not None and bg.image.name == img.name:
            bg_slot = bg
            break
    if bg_slot is None:
        bg_slot = cam_data.background_images.new()

    bg_slot.image = img
    bg_slot.alpha = 0.65
    bg_slot.display_depth = "FRONT"
    bg_slot.frame_method = "FIT"
    return f"Updated Camera Background on '{cam_obj.name}'"


def apply_as_reference_plane(context, png_bytes: bytes) -> str:
    scene = context.scene
    cam_obj = scene.camera
    if cam_obj is None or cam_obj.type != "CAMERA":
        raise RuntimeError("No active scene Camera found for Reference Plane")

    img = load_pulled_image(png_bytes)
    plane_name = "Saier_RefPlane"
    plane = bpy.data.objects.get(plane_name)
    if plane is None:
        mesh = bpy.data.meshes.new(f"{plane_name}_Mesh")
        mesh.from_pydata(
            [(-0.5, -0.5, 0.0), (0.5, -0.5, 0.0), (0.5, 0.5, 0.0), (-0.5, 0.5, 0.0)],
            [],
            [(0, 1, 2, 3)],
        )
        uv_layer = mesh.uv_layers.new(name="UVMap")
        uvs = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        for loop_idx, uv in enumerate(uvs):
            uv_layer.data[loop_idx].uv = uv
        mesh.update()
        plane = bpy.data.objects.new(plane_name, mesh)
        scene.collection.objects.link(plane)

    cam_data = cam_obj.data
    dist = 3.0
    fov_x = 2.0 * math.atan(cam_data.sensor_width / (2.0 * max(1.0, cam_data.lens)))
    plane_w = 2.0 * dist * math.tan(fov_x * 0.5)
    aspect = float(img.size[1]) / float(max(1, img.size[0])) if img.size[0] > 0 else 1.0
    plane_h = plane_w * aspect

    cam_mat = cam_obj.matrix_world
    fwd = (cam_mat.to_3x3() @ Vector((0.0, 0.0, -1.0))).normalized()
    plane.location = cam_mat.translation + fwd * dist
    plane.rotation_euler = cam_obj.rotation_euler
    plane.scale = (plane_w, plane_h, 1.0)

    mat = _ensure_image_material("Saier_RefPlane_Mat", img, use_window_coords=False)
    if len(plane.data.materials) == 0:
        plane.data.materials.append(mat)
    else:
        plane.data.materials[0] = mat
    return f"Placed '{plane_name}' aligned to '{cam_obj.name}'"


def apply_as_camera_projection_material(context, png_bytes: bytes) -> str:
    scene = context.scene
    cam_obj = scene.camera
    if cam_obj is None or cam_obj.type != "CAMERA":
        raise RuntimeError("No active scene Camera found for Camera Projection")

    target = context.active_object
    if target is None or target.type != "MESH":
        raise RuntimeError("Select a Mesh object to receive Saier Camera Projection")

    img = load_pulled_image(png_bytes)
    mat = _ensure_image_material("Saier_CameraProj_Mat", img, use_window_coords=True)
    if len(target.data.materials) == 0:
        target.data.materials.append(mat)
    else:
        target.data.materials[0] = mat

    mod = target.modifiers.get("Saier_UVProject")
    if mod is None:
        mod = target.modifiers.new(name="Saier_UVProject", type="UV_PROJECT")
    mod.projector_count = 1
    mod.projectors[0].object = cam_obj
    return f"Applied Camera Projection material & UV_PROJECT to '{target.name}'"


def _ensure_image_material(mat_name: str, img, use_window_coords: bool):
    mat = bpy.data.materials.get(mat_name)
    if mat is None:
        mat = bpy.data.materials.new(name=mat_name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    out.location = (400, 0)
    emit = nodes.new("ShaderNodeEmission")
    emit.location = (180, 0)
    tex = nodes.new("ShaderNodeTexImage")
    tex.location = (-120, 0)
    tex.image = img
    tex.extension = "CLIP"
    coord = nodes.new("ShaderNodeTexCoord")
    coord.location = (-360, 0)

    if use_window_coords:
        links.new(coord.outputs["Window"], tex.inputs["Vector"])
    else:
        links.new(coord.outputs["UV"], tex.inputs["Vector"])
    links.new(tex.outputs["Color"], emit.inputs["Color"])
    links.new(emit.outputs["Emission"], out.inputs["Surface"])
    return mat


def current_viewport_signature(context) -> tuple[Any, ...] | None:
    scene = context.scene
    _space, r3d = find_active_view3d(context)
    cam = getattr(scene, "camera", None)
    cam_sig = tuple(round(v, 4) for v in cam.matrix_world.to_translation()) if cam else ()
    r3d_sig = (
        tuple(round(v, 4) for row in r3d.view_matrix for v in row)
        if r3d is not None
        else ()
    )
    return (scene.frame_current, cam_sig, r3d_sig)
