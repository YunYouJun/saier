"""Saier Studio Bridge — Blender 5.2 LTS / 4.5 LTS+ Extension."""

from __future__ import annotations

import time
import bpy
from bpy.app.handlers import persistent

from . import bridge_client, camera_sync, render_passes

_LIVE_STATE = {
    "enabled": False,
    "dirty": False,
    "last_change_ts": 0.0,
    "last_sig": None,
}


class SaierBridgeProperties(bpy.types.PropertyGroup):
    host: bpy.props.StringProperty(
        name="Host",
        default="127.0.0.1",
        description="Local Saier Studio bridge host",
    )
    port: bpy.props.IntProperty(
        name="Port",
        default=47392,
        min=1024,
        max=65535,
        description="Local Saier Studio bridge port",
    )
    capture_mode: bpy.props.EnumProperty(
        name="Source",
        items=[
            ("VIEWPORT", "Viewport (Fast)", "Capture active 3D viewport directly"),
            ("RENDER", "Camera Render", "Render through active scene camera"),
        ],
        default="VIEWPORT",
    )
    resolution_cap: bpy.props.IntProperty(
        name="Max Size",
        default=1024,
        min=256,
        max=4096,
        description="Max pixel dimension pushed to Saier Studio",
    )
    include_shaded: bpy.props.BoolProperty(
        name="Shaded Pass",
        default=True,
        description="Push viewport/render shaded reference layer",
    )
    include_lineart: bpy.props.BoolProperty(
        name="Line Art Pass",
        default=False,
        description="Render clean Freestyle line pass with automatic transparent background",
    )
    auto_perspective_guide: bpy.props.BoolProperty(
        name="Sync Perspective Guide",
        default=True,
        description="Align Saier 1/2/3-point perspective ruler to Blender camera",
    )
    live_debounce_ms: bpy.props.IntProperty(
        name="Debounce (ms)",
        default=220,
        min=80,
        max=2000,
        description="Wait duration after viewport/scene edits before auto-sync",
    )
    pull_source: bpy.props.EnumProperty(
        name="Pull Source",
        items=[
            ("composite", "Full Canvas", "Pull flattened Saier composite"),
            ("active_layer", "Active Layer", "Pull only active transparent layer"),
        ],
        default="composite",
    )
    pull_target: bpy.props.EnumProperty(
        name="Apply As",
        items=[
            ("CAMERA_BG", "Camera Background", "Attach to active Camera background image"),
            ("REF_PLANE", "Reference Plane", "Create/update camera-aligned reference plane"),
            ("CAMERA_PROJ", "Camera Projection", "Apply Window/UV_PROJECT material to active mesh"),
        ],
        default="CAMERA_BG",
    )
    status_text: bpy.props.StringProperty(
        name="Status",
        default="Ready",
    )


def execute_push(context) -> str:
    props = context.scene.saier_bridge
    if not props.include_shaded and not props.include_lineart:
        raise RuntimeError("Enable at least one pass (Shaded or Line Art)")

    passes, res = render_passes.capture_passes(
        context,
        capture_mode=props.capture_mode,
        max_dim=props.resolution_cap,
        include_shaded=props.include_shaded,
        include_lineart=props.include_lineart,
    )
    prefer_viewport = props.capture_mode == "VIEWPORT" and not bpy.app.background
    cam_payload = camera_sync.extract_camera_payload(
        context,
        resolution=res,
        prefer_viewport=prefer_viewport,
    )

    payload = {
        "scene_name": context.scene.name,
        "blender_version": ".".join(str(x) for x in bpy.app.version),
        "frame": int(context.scene.frame_current),
        "camera": cam_payload,
        "passes": passes,
        "auto_perspective_guide": bool(props.auto_perspective_guide),
    }
    resp = bridge_client.push_sync(props.host, props.port, payload)
    msg = f"Synced {resp.get('received_passes', len(passes))} pass(es)"
    props.status_text = msg
    return msg


class SAIER_OT_test_connection(bpy.types.Operator):
    bl_idname = "saier.test_connection"
    bl_label = "Test Connection"
    bl_description = "Ping local Saier Studio bridge"

    def execute(self, context):
        props = context.scene.saier_bridge
        try:
            health = bridge_client.check_health(props.host, props.port)
            msg = f"Connected ({health.get('app', 'Saier')} · syncs={health.get('sync_count', 0)})"
            props.status_text = msg
            self.report({"INFO"}, msg)
            return {"FINISHED"}
        except Exception as exc:
            props.status_text = str(exc)
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class SAIER_OT_push_now(bpy.types.Operator):
    bl_idname = "saier.push_now"
    bl_label = "Push to Saier"
    bl_description = "Push current Blender passes & camera perspective to Saier Studio"

    def execute(self, context):
        props = context.scene.saier_bridge
        try:
            msg = execute_push(context)
            self.report({"INFO"}, msg)
            return {"FINISHED"}
        except Exception as exc:
            props.status_text = str(exc)
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class SAIER_OT_toggle_live_sync(bpy.types.Operator):
    bl_idname = "saier.toggle_live_sync"
    bl_label = "Toggle Live Sync"
    bl_description = "Automatically sync after orbiting viewport or posing bones"

    def execute(self, context):
        props = context.scene.saier_bridge
        _LIVE_STATE["enabled"] = not _LIVE_STATE["enabled"]
        _LIVE_STATE["dirty"] = False
        _LIVE_STATE["last_sig"] = render_passes.current_viewport_signature(context)
        if _LIVE_STATE["enabled"]:
            if not bpy.app.timers.is_registered(_live_sync_timer):
                bpy.app.timers.register(_live_sync_timer, first_interval=0.12)
            props.status_text = "Live Sync ON"
        else:
            props.status_text = "Live Sync OFF"
        return {"FINISHED"}


class SAIER_OT_pull_canvas(bpy.types.Operator):
    bl_idname = "saier.pull_canvas"
    bl_label = "Pull from Saier"
    bl_description = "Pull current Saier Studio canvas into Blender"

    def execute(self, context):
        props = context.scene.saier_bridge
        try:
            png_bytes = bridge_client.pull_canvas(props.host, props.port, mode=props.pull_source)
            if props.pull_target == "CAMERA_BG":
                msg = render_passes.apply_as_camera_background(context, png_bytes)
            elif props.pull_target == "REF_PLANE":
                msg = render_passes.apply_as_reference_plane(context, png_bytes)
            else:
                msg = render_passes.apply_as_camera_projection_material(context, png_bytes)
            props.status_text = msg
            self.report({"INFO"}, msg)
            return {"FINISHED"}
        except Exception as exc:
            props.status_text = str(exc)
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class SAIER_PT_bridge_panel(bpy.types.Panel):
    bl_label = "Saier Studio Bridge"
    bl_idname = "SAIER_PT_bridge_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Saier"

    def draw(self, context):
        layout = self.layout
        props = context.scene.saier_bridge

        box = layout.box()
        row = box.row(align=True)
        row.prop(props, "host")
        row.prop(props, "port")
        box.operator("saier.test_connection", icon="LINKED")

        col = layout.box()
        col.label(text="Blender → Saier")
        col.prop(props, "capture_mode")
        col.prop(props, "resolution_cap")
        row_passes = col.row(align=True)
        row_passes.prop(props, "include_shaded")
        row_passes.prop(props, "include_lineart")
        col.prop(props, "auto_perspective_guide")
        col.operator("saier.push_now", icon="EXPORT")

        live_row = col.row(align=True)
        live_row.operator(
            "saier.toggle_live_sync",
            text="Stop Live Sync" if _LIVE_STATE["enabled"] else "Start Live Sync",
            depress=_LIVE_STATE["enabled"],
            icon="REC",
        )
        col.prop(props, "live_debounce_ms")

        pull_box = layout.box()
        pull_box.label(text="Saier → Blender")
        pull_box.prop(props, "pull_source")
        pull_box.prop(props, "pull_target")
        pull_box.operator("saier.pull_canvas", icon="IMPORT")

        layout.label(text=props.status_text, icon="INFO")


@persistent
def _on_depsgraph_update(_scene, _depsgraph):
    if _LIVE_STATE["enabled"]:
        _LIVE_STATE["dirty"] = True
        _LIVE_STATE["last_change_ts"] = time.monotonic()


def _live_sync_timer():
    if not _LIVE_STATE["enabled"]:
        return None
    context = bpy.context
    if context is None or context.scene is None or not hasattr(context.scene, "saier_bridge"):
        return 0.25

    sig = render_passes.current_viewport_signature(context)
    now = time.monotonic()
    if sig != _LIVE_STATE["last_sig"]:
        _LIVE_STATE["last_sig"] = sig
        _LIVE_STATE["dirty"] = True
        _LIVE_STATE["last_change_ts"] = now

    debounce_s = max(0.08, float(context.scene.saier_bridge.live_debounce_ms) / 1000.0)
    if _LIVE_STATE["dirty"] and (now - _LIVE_STATE["last_change_ts"]) >= debounce_s:
        _LIVE_STATE["dirty"] = False
        try:
            execute_push(context)
        except Exception as exc:
            context.scene.saier_bridge.status_text = f"Live pause: {exc}"
    return 0.12


_CLASSES = (
    SaierBridgeProperties,
    SAIER_OT_test_connection,
    SAIER_OT_push_now,
    SAIER_OT_toggle_live_sync,
    SAIER_OT_pull_canvas,
    SAIER_PT_bridge_panel,
)


def register():
    for cls in _CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.saier_bridge = bpy.props.PointerProperty(type=SaierBridgeProperties)
    if _on_depsgraph_update not in bpy.app.handlers.depsgraph_update_post:
        bpy.app.handlers.depsgraph_update_post.append(_on_depsgraph_update)


def unregister():
    _LIVE_STATE["enabled"] = False
    if _on_depsgraph_update in bpy.app.handlers.depsgraph_update_post:
        bpy.app.handlers.depsgraph_update_post.remove(_on_depsgraph_update)
    if hasattr(bpy.types.Scene, "saier_bridge"):
        del bpy.types.Scene.saier_bridge
    for cls in reversed(_CLASSES):
        bpy.utils.unregister_class(cls)
