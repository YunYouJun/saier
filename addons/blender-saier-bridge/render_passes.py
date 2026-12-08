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
            scene_name = getattr(scene, "name", None)
            override = {"scene": scene} if hasattr(context, "temp_override") else {}
            if override:
                with context.temp_override(**override):
                    if scene_name:
                        bpy.ops.render.render(write_still=True, scene=scene_name)
                    else:
                        bpy.ops.render.render(write_still=True)
            elif scene_name:
                bpy.ops.render.render(write_still=True, scene=scene_name)
            else:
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


def _get_compositor_tree_5x(scene):
    """Returns (tree, restore_fn) for Blender 5.0+/5.2 LTS (`compositing_node_group`) without touching existing groups."""
    prev_group = scene.compositing_node_group
    temp_group = bpy.data.node_groups.new("Saier_DepthTempComp", "CompositorNodeTree")
    scene.compositing_node_group = temp_group

    def _restore_5x():
        scene.compositing_node_group = prev_group
        if temp_group is not None and temp_group.name in bpy.data.node_groups:
            bpy.data.node_groups.remove(temp_group)

    return temp_group, _restore_5x


def _ensure_group_output_image_socket(tree):
    interface = getattr(tree, "interface", None)
    if interface is not None and hasattr(interface, "items_tree") and hasattr(interface, "new_socket"):
        for item in interface.items_tree:
            if getattr(item, "in_out", None) == "OUTPUT" and getattr(item, "name", None) == "Image":
                return
        interface.new_socket(name="Image", in_out="OUTPUT", socket_type="NodeSocketColor")


def _resolve_comp_image_input(comp):
    comp_image_input = comp.inputs.get("Image") if hasattr(comp.inputs, "get") else None
    if comp_image_input is None and "Image" in comp.inputs:
        comp_image_input = comp.inputs["Image"]
    if comp_image_input is None:
        comp_image_input = comp.inputs[0]
    return comp_image_input


def _create_map_range_node(nodes, *, prefer_shader: bool):
    candidates = (
        ("ShaderNodeMapRange", "CompositorNodeMapRange")
        if prefer_shader
        else ("CompositorNodeMapRange", "ShaderNodeMapRange")
    )
    last_err = None
    for bl_idname in candidates:
        try:
            return nodes.new(bl_idname)
        except Exception as exc:
            last_err = exc
    raise RuntimeError(f"Failed to create Map Range node: {last_err}")


def _build_compositor_socket_graph(
    tree,
    target_scene,
    target_view_layer,
    use_group_output: bool,
    socket_names: tuple[str, ...],
    normalize_invert: bool = False,
    depth_range: tuple[float, float] | None = None,
):
    nodes = tree.nodes
    links = tree.links
    nodes.clear()

    if use_group_output:
        _ensure_group_output_image_socket(tree)

    rl = nodes.new("CompositorNodeRLayers")
    rl.location = (-400, 0)
    if hasattr(rl, "scene"):
        rl.scene = target_scene
    vl_name = getattr(target_view_layer, "name", None)
    if vl_name and hasattr(rl, "layer"):
        rl.layer = vl_name

    src_socket = None
    for s_name in socket_names:
        src_socket = rl.outputs.get(s_name)
        if src_socket is not None:
            break
    if src_socket is None:
        raise RuntimeError(f"Render Layers node has none of sockets {socket_names}")

    if use_group_output:
        comp = nodes.new("NodeGroupOutput")
    else:
        comp = nodes.new("CompositorNodeComposite")
    comp.location = (500, 0)

    comp_image_input = _resolve_comp_image_input(comp)
    out_socket = src_socket
    if normalize_invert:
        set_alpha = nodes.new("CompositorNodeSetAlpha")
        set_alpha.location = (280, 0)

        if depth_range is not None and (depth_range[1] - depth_range[0]) > 1e-4:
            min_d, max_d = depth_range
            map_range = _create_map_range_node(nodes, prefer_shader=use_group_output)
            map_range.location = (-80, 0)
            if hasattr(map_range, "clamp"):
                map_range.clamp = True
            if hasattr(map_range, "use_clamp"):
                map_range.use_clamp = True
            map_range.inputs[1].default_value = float(min_d)
            map_range.inputs[2].default_value = float(max_d)
            map_range.inputs[3].default_value = 1.0
            map_range.inputs[4].default_value = 0.0

            links.new(src_socket, map_range.inputs[0])
            links.new(map_range.outputs[0], set_alpha.inputs["Image"])
        else:
            norm = nodes.new("CompositorNodeNormalize")
            norm.location = (-160, 0)

            invert = nodes.new("CompositorNodeInvert")
            invert.location = (60, 0)
            for fac_name in ("Factor", "Fac"):
                if fac_name in invert.inputs:
                    invert.inputs[fac_name].default_value = 1.0
                    break

            links.new(src_socket, norm.inputs[0])
            links.new(norm.outputs[0], invert.inputs["Color"])
            links.new(invert.outputs["Color"], set_alpha.inputs["Image"])

        if "Alpha" in rl.outputs and "Alpha" in set_alpha.inputs:
            links.new(rl.outputs["Alpha"], set_alpha.inputs["Alpha"])
        out_socket = set_alpha.outputs["Image"]

    links.new(out_socket, comp_image_input)


def _remove_temp_scene(temp_scene):
    try:
        bpy.data.scenes.remove(temp_scene, do_unlink=True)
    except TypeError:
        bpy.data.scenes.remove(temp_scene)


def _capture_compositor_pass(
    context,
    scene,
    res_w: int,
    res_h: int,
    *,
    view_layer_attrs: tuple[str, ...],
    socket_names: tuple[str, ...],
    normalize_invert: bool = False,
    depth_range: tuple[float, float] | None = None,
    error_label: str = "Compositor pass",
) -> str:
    if scene.camera is None:
        raise RuntimeError(f"{error_label} requires an active scene Camera")

    if hasattr(scene, "compositing_node_group"):
        render = scene.render
        view_layer = context.view_layer
        prev_engine = render.engine
        prev_transparent = render.film_transparent
        view_settings = getattr(scene, "view_settings", None)
        prev_view_transform = (
            getattr(view_settings, "view_transform", None) if normalize_invert else None
        )
        prev_attrs = {
            attr: bool(getattr(view_layer, attr))
            for attr in view_layer_attrs
            if hasattr(view_layer, attr)
        }

        tree, restore_tree = _get_compositor_tree_5x(scene)
        try:
            render.engine = resolve_fast_engine(scene, prefer_workbench=False)
            render.film_transparent = True
            if normalize_invert and prev_view_transform is not None:
                try:
                    view_settings.view_transform = "Raw"
                except Exception:
                    pass
            for attr in prev_attrs:
                setattr(view_layer, attr, True)

            _build_compositor_socket_graph(
                tree,
                scene,
                view_layer,
                use_group_output=True,
                socket_names=socket_names,
                normalize_invert=normalize_invert,
                depth_range=depth_range,
            )
            return _render_to_png_base64(context, scene, use_opengl=False, res_w=res_w, res_h=res_h)
        finally:
            restore_tree()
            render.engine = prev_engine
            render.film_transparent = prev_transparent
            if normalize_invert and prev_view_transform is not None:
                try:
                    view_settings.view_transform = prev_view_transform
                except Exception:
                    pass
            for attr, val in prev_attrs.items():
                setattr(view_layer, attr, val)

    # Blender 4.x fallback: operate exclusively inside a temporary linked scene copy
    # so the live scene.node_tree, render settings, and view-layer passes remain untouched.
    temp_scene = scene.copy()
    try:
        temp_render = temp_scene.render
        active_vl_name = getattr(getattr(context, "view_layer", None), "name", None)
        temp_view_layers = getattr(temp_scene, "view_layers", None)
        temp_vl = None
        if temp_view_layers is not None:
            if active_vl_name and hasattr(temp_view_layers, "get"):
                temp_vl = temp_view_layers.get(active_vl_name)
            if temp_vl is None and len(temp_view_layers) > 0:
                temp_vl = temp_view_layers[0]

        temp_render.engine = resolve_fast_engine(temp_scene, prefer_workbench=False)
        temp_render.film_transparent = True
        if normalize_invert:
            vs = getattr(temp_scene, "view_settings", None)
            if vs is not None and hasattr(vs, "view_transform"):
                try:
                    vs.view_transform = "Raw"
                except Exception:
                    pass
        if temp_vl is not None:
            for attr in view_layer_attrs:
                if hasattr(temp_vl, attr):
                    setattr(temp_vl, attr, True)

        temp_scene.use_nodes = True
        tree = temp_scene.node_tree
        if tree is None:
            raise RuntimeError("Temporary Blender 4.x scene has no compositor node_tree")

        _build_compositor_socket_graph(
            tree,
            temp_scene,
            temp_vl,
            use_group_output=False,
            socket_names=socket_names,
            normalize_invert=normalize_invert,
            depth_range=depth_range,
        )
        return _render_to_png_base64(
            context, temp_scene, use_opengl=False, res_w=res_w, res_h=res_h
        )
    finally:
        _remove_temp_scene(temp_scene)


def _capture_depth_pass(
    context,
    scene,
    res_w: int,
    res_h: int,
    depth_range: tuple[float, float] | None = None,
) -> str:
    return _capture_compositor_pass(
        context,
        scene,
        res_w,
        res_h,
        view_layer_attrs=("use_pass_z", "use_pass_mist"),
        socket_names=("Depth", "Z", "Mist"),
        normalize_invert=True,
        depth_range=depth_range,
        error_label="Depth pass",
    )


def _capture_shadow_ao_pass(context, scene, res_w: int, res_h: int) -> str:
    return _capture_compositor_pass(
        context,
        scene,
        res_w,
        res_h,
        view_layer_attrs=("use_pass_ambient_occlusion", "use_pass_shadow"),
        socket_names=("AO", "Shadow"),
        normalize_invert=False,
        error_label="Shadow/AO pass",
    )


def _capture_emission_pass(context, scene, res_w: int, res_h: int) -> str:
    return _capture_compositor_pass(
        context,
        scene,
        res_w,
        res_h,
        view_layer_attrs=("use_pass_emit",),
        socket_names=("Emit", "Emission"),
        normalize_invert=False,
        error_label="Emission pass",
    )


def _collection_has_3d_content(lc) -> bool:
    for obj in getattr(lc.collection, "all_objects", ()):
        if getattr(obj, "name", "") != "Saier_RefPlane":
            return True
    return False


def _capture_collection_passes(
    context,
    scene,
    use_opengl: bool,
    res_w: int,
    res_h: int,
    use_holdout: bool = True,
) -> list[dict[str, Any]]:
    view_layer = context.view_layer
    root_children = list(view_layer.layer_collection.children)
    active_cols = [
        lc
        for lc in root_children
        if not lc.exclude and lc.is_visible and _collection_has_3d_content(lc)
    ]
    if not active_cols:
        return []

    render = scene.render
    prev_transparent = render.film_transparent
    prev_excludes = [(lc, lc.exclude) for lc in root_children]
    was_excluded_by_id = {id(lc): was_excl for lc, was_excl in prev_excludes}
    supports_holdout = (
        use_holdout
        and not use_opengl
        and all(hasattr(lc, "holdout") for lc in root_children)
    )
    prev_holdouts = (
        [(lc, bool(lc.holdout)) for lc in root_children] if supports_holdout else []
    )
    passes: list[dict[str, Any]] = []

    try:
        render.film_transparent = True
        for target_lc in active_cols:
            if supports_holdout:
                for lc in root_children:
                    lc.holdout = lc != target_lc and not was_excluded_by_id[id(lc)]
            else:
                for lc in root_children:
                    lc.exclude = lc != target_lc
            b64 = _render_to_png_base64(
                context, scene, use_opengl=use_opengl, res_w=res_w, res_h=res_h
            )
            col_name = target_lc.collection.name
            upper = col_name.upper()
            insert_above = upper.startswith(("FG", "FRONT", "TOP", "前景"))
            passes.append(
                {
                    "kind": "shaded",
                    "png_base64": b64,
                    "auto_white_to_alpha": False,
                    "opacity": 1.0,
                    "blend_mode": "Normal",
                    "slot_name": f"col:{col_name}",
                    "layer_name": f"Blender · {col_name}",
                    "insert_above_active": insert_above,
                }
            )
    finally:
        render.film_transparent = prev_transparent
        for lc, was_excluded in prev_excludes:
            lc.exclude = was_excluded
        for lc, was_holdout in prev_holdouts:
            lc.holdout = was_holdout

    return passes


class _RefPlaneCaptureGuard:
    """Temporarily hides Saier_RefPlane from direct camera capture while optionally preserving cast shadows."""

    def __init__(self, use_opengl: bool, cast_shadow: bool):
        self.use_opengl = use_opengl
        self.cast_shadow = cast_shadow
        self.plane = None
        self.prev_hide_viewport = None
        self.prev_hide_render = None
        self.prev_vis_cam = None
        self.prev_vis_shadow = None

    def __enter__(self):
        objects = getattr(bpy.data, "objects", None)
        plane = objects.get("Saier_RefPlane") if objects is not None else None
        if plane is None:
            return self
        self.plane = plane
        self.prev_hide_viewport = getattr(plane, "hide_viewport", None)
        self.prev_hide_render = getattr(plane, "hide_render", None)
        self.prev_vis_cam = getattr(plane, "visible_camera", None)
        self.prev_vis_shadow = getattr(plane, "visible_shadow", None)

        if self.use_opengl:
            if hasattr(plane, "hide_viewport"):
                plane.hide_viewport = True
        elif hasattr(plane, "visible_camera"):
            plane.visible_camera = False
            if hasattr(plane, "visible_shadow"):
                plane.visible_shadow = bool(self.cast_shadow)
        elif hasattr(plane, "hide_render"):
            plane.hide_render = True
        return self

    def __exit__(self, _exc_type, _exc, _tb):
        plane = self.plane
        if plane is None:
            return
        if self.prev_hide_viewport is not None:
            plane.hide_viewport = self.prev_hide_viewport
        if self.prev_hide_render is not None:
            plane.hide_render = self.prev_hide_render
        if self.prev_vis_cam is not None:
            plane.visible_camera = self.prev_vis_cam
        if self.prev_vis_shadow is not None:
            plane.visible_shadow = self.prev_vis_shadow


def resolve_capture_uses_opengl(
    context,
    capture_mode: str,
    *,
    include_depth: bool = False,
    include_shadow_ao: bool = False,
    include_emission: bool = False,
) -> bool:
    use_opengl = capture_mode == "VIEWPORT" and not bpy.app.background
    scene = getattr(context, "scene", None)
    if (
        use_opengl
        and (include_depth or include_shadow_ao or include_emission)
        and scene is not None
        and getattr(scene, "camera", None) is not None
    ):
        space, rv3d = find_active_view3d(context)
        if getattr(rv3d, "view_perspective", None) != "CAMERA":
            return False
        if getattr(space, "use_local_camera", False) and getattr(space, "camera", None) != scene.camera:
            return False
    return use_opengl


def capture_passes(
    context,
    capture_mode: str,
    max_dim: int,
    include_shaded: bool,
    include_lineart: bool,
    include_depth: bool = False,
    split_collections: bool = False,
    include_shadow_ao: bool = False,
    include_emission: bool = False,
    use_holdout_collections: bool = True,
    ref_plane_cast_shadow: bool = True,
) -> tuple[list[dict[str, Any]], tuple[int, int]]:
    scene = context.scene
    res_w, res_h = compute_scaled_resolution(scene, max_dim)
    if scene.camera is None:
        include_depth = False
        include_shadow_ao = False
        include_emission = False
    use_opengl = resolve_capture_uses_opengl(
        context,
        capture_mode,
        include_depth=include_depth,
        include_shadow_ao=include_shadow_ao,
        include_emission=include_emission,
    )
    passes: list[dict[str, Any]] = []

    with _RefPlaneCaptureGuard(use_opengl=use_opengl, cast_shadow=ref_plane_cast_shadow):
        if split_collections:
            passes.extend(
                _capture_collection_passes(
                    context,
                    scene,
                    use_opengl=use_opengl,
                    res_w=res_w,
                    res_h=res_h,
                    use_holdout=use_holdout_collections,
                )
            )

        if include_shaded:
            b64 = _render_to_png_base64(
                context, scene, use_opengl=use_opengl, res_w=res_w, res_h=res_h
            )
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

        if include_shadow_ao:
            ao_b64 = _capture_shadow_ao_pass(context, scene, res_w=res_w, res_h=res_h)
            passes.append(
                {
                    "kind": "shadow_ao",
                    "png_base64": ao_b64,
                    "auto_white_to_alpha": False,
                    "opacity": 0.45,
                    "blend_mode": "Multiply",
                    "insert_above_active": True,
                }
            )

        if include_emission:
            emit_b64 = _capture_emission_pass(context, scene, res_w=res_w, res_h=res_h)
            passes.append(
                {
                    "kind": "emission",
                    "png_base64": emit_b64,
                    "auto_white_to_alpha": False,
                    "opacity": 0.85,
                    "blend_mode": "Screen",
                    "insert_above_active": True,
                }
            )

        if include_depth:
            depth_range = compute_frustum_depth_range(context, scene)
            depth_b64 = _capture_depth_pass(
                context, scene, res_w=res_w, res_h=res_h, depth_range=depth_range
            )
            passes.append(
                {
                    "kind": "depth",
                    "png_base64": depth_b64,
                    "auto_white_to_alpha": False,
                    "opacity": 0.0,
                    "blend_mode": "Normal",
                }
            )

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


def _compute_plane_size_at_distance(
    cam_obj,
    dist: float,
    img,
    scene,
) -> tuple[float, float]:
    cam_data = cam_obj.data
    fov_x = 2.0 * math.atan(cam_data.sensor_width / (2.0 * max(1.0, cam_data.lens)))
    plane_w = 2.0 * dist * math.tan(fov_x * 0.5)
    if img is not None and getattr(img, "size", (0, 0))[0] > 0:
        aspect = float(img.size[1]) / float(max(1, img.size[0]))
    else:
        aspect = float(max(1, scene.render.resolution_y)) / float(max(1, scene.render.resolution_x))
    return plane_w, plane_w * aspect


def reposition_reference_plane(context, dist: float) -> bool:
    scene = getattr(context, "scene", None)
    if scene is None:
        return False
    cam_obj = getattr(scene, "camera", None)
    if cam_obj is None or cam_obj.type != "CAMERA":
        return False
    plane = bpy.data.objects.get("Saier_RefPlane")
    if plane is None:
        return False

    img = bpy.data.images.get("SaierCanvas.png")
    d = max(0.1, float(dist))
    plane_w, plane_h = _compute_plane_size_at_distance(cam_obj, d, img, scene)
    cam_mat = cam_obj.matrix_world
    fwd = (cam_mat.to_3x3() @ Vector((0.0, 0.0, -1.0))).normalized()
    plane.location = cam_mat.translation + fwd * d
    plane.rotation_euler = cam_obj.rotation_euler
    plane.scale = (plane_w, plane_h, 1.0)
    return True


def compute_frustum_depth_range(context, scene) -> tuple[float, float] | None:
    if scene is None:
        return None
    cam_obj = getattr(scene, "camera", None)
    if (
        cam_obj is None
        or getattr(cam_obj, "type", None) != "CAMERA"
        or not hasattr(cam_obj, "matrix_world")
    ):
        return None

    cam_data = getattr(cam_obj, "data", None)
    render = getattr(scene, "render", None)
    rx = float(max(1, getattr(render, "resolution_x", 1024))) * float(
        getattr(render, "pixel_aspect_x", 1.0)
    )
    ry = float(max(1, getattr(render, "resolution_y", 1024))) * float(
        getattr(render, "pixel_aspect_y", 1.0)
    )
    aspect = rx / max(1e-6, ry)

    clip_start = max(0.01, float(getattr(cam_data, "clip_start", 0.1)))
    clip_end = max(clip_start + 0.01, float(getattr(cam_data, "clip_end", 1000.0)))
    cam_type = str(getattr(cam_data, "type", "PERSP"))
    sensor_fit = str(getattr(cam_data, "sensor_fit", "AUTO"))

    frame = None
    view_frame_fn = getattr(cam_data, "view_frame", None)
    if callable(view_frame_fn):
        try:
            frame = view_frame_fn(scene=scene)
        except TypeError:
            frame = view_frame_fn()

    if cam_type == "ORTHO":
        if frame and len(frame) >= 4:
            x_min = min(float(v.x) for v in frame)
            x_max = max(float(v.x) for v in frame)
            y_min = min(float(v.y) for v in frame)
            y_max = max(float(v.y) for v in frame)
        else:
            ortho_scale = max(1e-4, float(getattr(cam_data, "ortho_scale", 6.0)))
            if sensor_fit == "VERTICAL" or (sensor_fit == "AUTO" and aspect < 1.0):
                half_h = ortho_scale * 0.5
                half_w = half_h * aspect
            else:
                half_w = ortho_scale * 0.5
                half_h = half_w / max(1e-6, aspect)
            shift_base = max(half_w * 2.0, half_h * 2.0)
            cx_off = float(getattr(cam_data, "shift_x", 0.0)) * shift_base
            cy_off = float(getattr(cam_data, "shift_y", 0.0)) * shift_base
            x_min, x_max = cx_off - half_w, cx_off + half_w
            y_min, y_max = cy_off - half_h, cy_off + half_h
    else:
        if frame and len(frame) >= 4:
            x_ratios = [float(v.x) / max(1e-6, -float(v.z)) for v in frame]
            y_ratios = [float(v.y) / max(1e-6, -float(v.z)) for v in frame]
            x_min_ratio, x_max_ratio = min(x_ratios), max(x_ratios)
            y_min_ratio, y_max_ratio = min(y_ratios), max(y_ratios)
        else:
            lens = max(1.0, float(getattr(cam_data, "lens", 50.0)))
            sw = max(1e-3, float(getattr(cam_data, "sensor_width", 36.0)))
            sh = max(1e-3, float(getattr(cam_data, "sensor_height", 24.0)))
            if sensor_fit == "VERTICAL":
                half_h_ratio = (sh * 0.5) / lens
                half_w_ratio = half_h_ratio * aspect
            elif sensor_fit == "AUTO" and aspect < 1.0:
                half_h_ratio = (sw * 0.5) / lens
                half_w_ratio = half_h_ratio * aspect
            else:
                half_w_ratio = (sw * 0.5) / lens
                half_h_ratio = half_w_ratio / max(1e-6, aspect)
            shift_base = max(half_w_ratio * 2.0, half_h_ratio * 2.0)
            rx_off = float(getattr(cam_data, "shift_x", 0.0)) * shift_base
            ry_off = float(getattr(cam_data, "shift_y", 0.0)) * shift_base
            x_min_ratio, x_max_ratio = rx_off - half_w_ratio, rx_off + half_w_ratio
            y_min_ratio, y_max_ratio = ry_off - half_h_ratio, ry_off + half_h_ratio

    cam_inv = cam_obj.matrix_world.inverted()
    min_d = float("inf")
    max_d = float("-inf")
    for obj in getattr(scene, "objects", ()):
        if obj.name == "Saier_RefPlane" or getattr(obj, "type", "") != "MESH":
            continue
        if getattr(obj, "hide_render", False):
            continue
        if hasattr(obj, "visible_get") and not obj.visible_get():
            continue
        mat = obj.matrix_world
        cam_corners: list[tuple[float, float, float]] = []
        for corner in obj.bound_box:
            cam_pt = cam_inv @ (mat @ Vector(corner))
            cam_corners.append((float(cam_pt.x), float(cam_pt.y), -float(cam_pt.z)))
        if not cam_corners:
            continue

        # 6-plane separating-axis culling against the active camera frustum (including lens shift).
        if all(d < clip_start for _, _, d in cam_corners):
            continue
        if all(d > clip_end for _, _, d in cam_corners):
            continue
        if cam_type == "ORTHO":
            if (
                all(cx < x_min for cx, _, _ in cam_corners)
                or all(cx > x_max for cx, _, _ in cam_corners)
                or all(cy < y_min for _, cy, _ in cam_corners)
                or all(cy > y_max for _, cy, _ in cam_corners)
            ):
                continue
        else:
            if (
                all(cx - d * x_min_ratio < 0.0 for cx, _, d in cam_corners)
                or all(cx - d * x_max_ratio > 0.0 for cx, _, d in cam_corners)
                or all(cy - d * y_min_ratio < 0.0 for _, cy, d in cam_corners)
                or all(cy - d * y_max_ratio > 0.0 for _, cy, d in cam_corners)
            ):
                continue

        for _, _, d in cam_corners:
            clamped_d = min(clip_end, max(clip_start, d))
            min_d = min(min_d, clamped_d)
            max_d = max(max_d, clamped_d)

    if not math.isfinite(min_d) or not math.isfinite(max_d) or (max_d - min_d) <= 1e-4:
        return None
    return min_d, max_d


def compute_ref_plane_depth_norm(context) -> float | None:
    scene = getattr(context, "scene", None)
    if scene is None:
        return None
    cam_obj = getattr(scene, "camera", None)
    if cam_obj is None or cam_obj.type != "CAMERA":
        return None
    plane = bpy.data.objects.get("Saier_RefPlane")
    if plane is None:
        return None

    cam_inv = cam_obj.matrix_world.inverted()
    plane_cam = cam_inv @ plane.matrix_world.translation
    plane_d = -float(plane_cam.z)
    if plane_d <= 0.01:
        return None

    depth_range = compute_frustum_depth_range(context, scene)
    if depth_range is None:
        return None
    min_d, max_d = depth_range
    t = (plane_d - min_d) / (max_d - min_d)
    return max(0.02, min(0.98, t))


def apply_as_reference_plane(
    context,
    png_bytes: bytes,
    distance: float = 3.0,
    cast_shadow: bool = True,
) -> str:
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

    dist = max(0.1, float(distance))
    plane_w, plane_h = _compute_plane_size_at_distance(cam_obj, dist, img, scene)

    cam_mat = cam_obj.matrix_world
    fwd = (cam_mat.to_3x3() @ Vector((0.0, 0.0, -1.0))).normalized()
    plane.location = cam_mat.translation + fwd * dist
    plane.rotation_euler = cam_obj.rotation_euler
    plane.scale = (plane_w, plane_h, 1.0)
    if hasattr(plane, "visible_shadow"):
        plane.visible_shadow = bool(cast_shadow)

    mat = _ensure_image_material(
        "Saier_RefPlane_Mat", img, use_window_coords=False, transparent_alpha=True
    )
    if len(plane.data.materials) == 0:
        plane.data.materials.append(mat)
    else:
        plane.data.materials[0] = mat
    return f"Placed '{plane_name}' aligned to '{cam_obj.name}' (d={dist:.2f}m)"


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


def _ensure_image_material(
    mat_name: str,
    img,
    use_window_coords: bool,
    transparent_alpha: bool = False,
):
    mat = bpy.data.materials.get(mat_name)
    if mat is None:
        mat = bpy.data.materials.new(name=mat_name)
    mat.use_nodes = True
    if transparent_alpha and hasattr(mat, "blend_method"):
        mat.blend_method = "HASHED"
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    out.location = (440, 0)
    emit = nodes.new("ShaderNodeEmission")
    emit.location = (60, 40)
    tex = nodes.new("ShaderNodeTexImage")
    tex.location = (-200, 0)
    tex.image = img
    tex.extension = "CLIP"
    coord = nodes.new("ShaderNodeTexCoord")
    coord.location = (-440, 0)

    if use_window_coords:
        links.new(coord.outputs["Window"], tex.inputs["Vector"])
    else:
        links.new(coord.outputs["UV"], tex.inputs["Vector"])
    links.new(tex.outputs["Color"], emit.inputs["Color"])

    if transparent_alpha:
        transp = nodes.new("ShaderNodeBsdfTransparent")
        transp.location = (60, -120)
        mix = nodes.new("ShaderNodeMixShader")
        mix.location = (250, 0)
        links.new(tex.outputs["Alpha"], mix.inputs["Fac"])
        links.new(transp.outputs["BSDF"], mix.inputs[1])
        links.new(emit.outputs["Emission"], mix.inputs[2])
        links.new(mix.outputs["Shader"], out.inputs["Surface"])
    else:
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
