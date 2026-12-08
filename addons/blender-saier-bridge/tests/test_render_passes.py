"""Unit tests for Blender 4.x/5.x non-destructive depth pass capture."""

from __future__ import annotations

import base64
import contextlib
import importlib.util
from pathlib import Path
import sys
import types
import unittest


class _FakeSocket:
    def __init__(self, name: str):
        self.name = name
        self.default_value = None


class _FakeSocketMap(dict):
    def __getitem__(self, key):
        if isinstance(key, int) and key not in self:
            vals = list(self.values())
            if 0 <= key < len(vals):
                return vals[key]
        return super().__getitem__(key)


class _FakeRLOutputs:
    def __init__(self, rl_node, force_no_depth: bool = False):
        self._rl = rl_node
        self._force_no_depth = force_no_depth

    def _current(self):
        socks = {
            "Image": _FakeSocket("Image"),
            "Alpha": _FakeSocket("Alpha"),
        }
        if not self._force_no_depth:
            target_scene = getattr(self._rl, "scene", None)
            layer_name = getattr(self._rl, "layer", None)
            if target_scene is not None and hasattr(target_scene, "view_layers"):
                vl = target_scene.view_layers.get(layer_name) if layer_name else target_scene.view_layers[0]
                if vl is not None:
                    if getattr(vl, "use_pass_z", False):
                        socks["Depth"] = _FakeSocket("Depth")
                    if getattr(vl, "use_pass_ambient_occlusion", False):
                        socks["AO"] = _FakeSocket("AO")
                    if getattr(vl, "use_pass_emit", False):
                        socks["Emit"] = _FakeSocket("Emit")
        return socks

    def get(self, key, default=None):
        return self._current().get(key, default)

    def __contains__(self, key):
        return key in self._current()

    def __getitem__(self, key):
        return self._current()[key]


class _FakeNode:
    def __init__(
        self,
        bl_idname: str,
        name: str | None = None,
        default_scene=None,
        force_no_depth: bool = False,
        tree_interface=None,
    ):
        self.bl_idname = bl_idname
        self.name = name or bl_idname
        self.location = (0, 0)
        self.scene = default_scene
        self.layer = None
        if bl_idname == "NodeGroupOutput" and tree_interface is not None:
            out_names = [
                item.name
                for item in tree_interface.items_tree
                if item.in_out == "OUTPUT"
            ]
            self.inputs = _FakeSocketMap({n: _FakeSocket(n) for n in out_names})
        elif bl_idname == "CompositorNodeInvert":
            self.inputs = _FakeSocketMap(
                {
                    "Color": _FakeSocket("Color"),
                    "Factor": _FakeSocket("Factor"),
                }
            )
        elif bl_idname in ("ShaderNodeMapRange", "CompositorNodeMapRange"):
            self.clamp = False
            self.use_clamp = False
            self.inputs = _FakeSocketMap(
                {
                    0: _FakeSocket("Value"),
                    1: _FakeSocket("From Min"),
                    2: _FakeSocket("From Max"),
                    3: _FakeSocket("To Min"),
                    4: _FakeSocket("To Max"),
                }
            )
        else:
            self.inputs = _FakeSocketMap(
                {
                    0: _FakeSocket("Value"),
                    "Fac": _FakeSocket("Fac"),
                    "Color": _FakeSocket("Color"),
                    "Image": _FakeSocket("Image"),
                    "Alpha": _FakeSocket("Alpha"),
                }
            )
        if bl_idname in ("CompositorNodeRLayers", "ShaderNodeMapRange", "CompositorNodeMapRange"):
            if bl_idname == "CompositorNodeRLayers":
                self.outputs = _FakeRLOutputs(self, force_no_depth=force_no_depth)
            else:
                self.outputs = _FakeSocketMap({0: _FakeSocket("Result")})
        elif bl_idname in ("ShaderNodeMapRange", "CompositorNodeMapRange"):
            self.clamp = False
            self.use_clamp = False
            self.inputs = _FakeSocketMap(
                {
                    0: _FakeSocket("Value"),
                    1: _FakeSocket("From Min"),
                    2: _FakeSocket("From Max"),
                    3: _FakeSocket("To Min"),
                    4: _FakeSocket("To Max"),
                }
            )
        else:
            self.outputs = _FakeSocketMap(
                {
                    0: _FakeSocket("Value"),
                    "Color": _FakeSocket("Color"),
                    "Image": _FakeSocket("Image"),
                    "Alpha": _FakeSocket("Alpha"),
                }
            )


class _FakeNodeList(list):
    def __init__(
        self,
        initial=(),
        default_scene=None,
        force_no_depth: bool = False,
        forbid_legacy_composite: bool = False,
        tree_interface=None,
    ):
        super().__init__(initial)
        self._default_scene = default_scene
        self._force_no_depth = force_no_depth
        self._forbid_legacy_composite = forbid_legacy_composite
        self._tree_interface = tree_interface

    def new(self, bl_idname: str):
        if self._forbid_legacy_composite and bl_idname == "CompositorNodeComposite":
            raise RuntimeError("Node type CompositorNodeComposite undefined")
        node = _FakeNode(
            bl_idname,
            default_scene=self._default_scene,
            force_no_depth=self._force_no_depth,
            tree_interface=self._tree_interface,
        )
        self.append(node)
        return node


class _FakeLinks(list):
    def new(self, from_sock, to_sock):
        self.append((from_sock, to_sock))


class _FakeTreeInterface:
    def __init__(self):
        self.items_tree = []

    def new_socket(self, name: str, in_out: str, socket_type: str):
        sock = types.SimpleNamespace(name=name, in_out=in_out, socket_type=socket_type)
        self.items_tree.append(sock)
        return sock


class _FakeNodeTree:
    def __init__(
        self,
        nodes=None,
        links=None,
        default_scene=None,
        force_no_depth: bool = False,
        forbid_legacy_composite: bool = False,
    ):
        self.interface = _FakeTreeInterface()
        self.nodes = _FakeNodeList(
            nodes or [],
            default_scene=default_scene,
            force_no_depth=force_no_depth,
            forbid_legacy_composite=forbid_legacy_composite,
            tree_interface=self.interface,
        )
        self.links = _FakeLinks(links or [])

    def clone_for_scene(self, scene):
        cloned = _FakeNodeTree(
            default_scene=scene,
            force_no_depth=self.nodes._force_no_depth,
            forbid_legacy_composite=self.nodes._forbid_legacy_composite,
        )
        cloned.nodes.extend(
            [
                _FakeNode(
                    n.bl_idname,
                    n.name,
                    default_scene=scene,
                    force_no_depth=self.nodes._force_no_depth,
                )
                for n in self.nodes
            ]
        )
        cloned.links.extend(list(self.links))
        return cloned


class _FakeViewLayer:
    def __init__(self, name: str = "ViewLayer", children=()):
        self.name = name
        self.use_pass_z = False
        self.use_pass_mist = False
        self.use_pass_ambient_occlusion = False
        self.use_pass_shadow = False
        self.use_pass_emit = False
        self.layer_collection = types.SimpleNamespace(children=list(children))


class _FakeViewLayers(list):
    def get(self, name: str):
        for vl in self:
            if vl.name == name:
                return vl
        return None


class _FakeSceneRegistry(list):
    def remove(self, scene, do_unlink: bool = False):
        if scene in self:
            super().remove(scene)


class _FakeNodeGroupRegistry(dict):
    def __init__(self, default_scene=None, forbid_legacy_composite: bool = False):
        super().__init__()
        self._default_scene = default_scene
        self._forbid_legacy_composite = forbid_legacy_composite

    def new(self, name: str, tree_type: str):
        tree = _FakeNodeTree(
            default_scene=self._default_scene,
            forbid_legacy_composite=self._forbid_legacy_composite,
        )
        tree.name = name
        self[name] = tree
        return tree

    def remove(self, group):
        self.pop(group.name, None)


class _FakeScene:
    def __init__(self, name: str = "Scene", with_depth: bool = True, blender_5x: bool = False):
        self.name = name
        self.camera = object()
        self.use_nodes = True
        self._with_depth = with_depth
        self._blender_5x = blender_5x
        self.view_layers = _FakeViewLayers([_FakeViewLayer("ViewLayer")])
        self.objects = []
        if blender_5x:
            self.compositing_node_group = None
        else:
            self.node_tree = _FakeNodeTree(
                default_scene=self, force_no_depth=not with_depth
            )
            user_a = _FakeNode("CompositorNodeRLayers", "UserRL", default_scene=self)
            user_b = _FakeNode("CompositorNodeComposite", "UserComp", default_scene=self)
            self.node_tree.nodes.extend([user_a, user_b])
            self.node_tree.links.new(user_a.outputs["Image"], user_b.inputs["Image"])

        enum_item = types.SimpleNamespace(identifier="BLENDER_EEVEE_NEXT")
        engine_prop = types.SimpleNamespace(enum_items=[enum_item])
        bl_rna = types.SimpleNamespace(properties={"engine": engine_prop})
        self.render = types.SimpleNamespace(
            engine="CYCLES",
            film_transparent=False,
            filepath="",
            image_settings=types.SimpleNamespace(file_format="PNG", color_mode="RGBA"),
            resolution_x=64,
            resolution_y=64,
            resolution_percentage=100,
            bl_rna=bl_rna,
        )
        self._registry: _FakeSceneRegistry | None = None

    def copy(self):
        cloned = _FakeScene(
            name=f"{self.name}.001",
            with_depth=self._with_depth,
            blender_5x=self._blender_5x,
        )
        # In Blender 4.x, node_tree.nodes.new("CompositorNodeRLayers") defaults rl.scene
        # to the live scene (self) unless explicitly reassigned!
        cloned.node_tree = self.node_tree.clone_for_scene(self)
        cloned.use_nodes = self.use_nodes
        cloned.render.engine = self.render.engine
        cloned.render.film_transparent = self.render.film_transparent
        cloned._registry = self._registry
        if self._registry is not None:
            self._registry.append(cloned)
        return cloned


def _load_render_passes(
    render_error: Exception | None = None,
    with_depth: bool = True,
    blender_5x: bool = False,
):
    addon_dir = Path(__file__).resolve().parents[1]
    pkg_name = "blender_saier_bridge_testpkg"

    pkg_mod = types.ModuleType(pkg_name)
    pkg_mod.__path__ = [str(addon_dir)]
    cam_mod = types.ModuleType(f"{pkg_name}.camera_sync")
    cam_mod.find_active_view3d = lambda _context: (None, None)

    scene = _FakeScene("MainScene", with_depth=with_depth, blender_5x=blender_5x)
    scenes_reg = _FakeSceneRegistry([scene])
    scene._registry = scenes_reg
    node_groups_reg = _FakeNodeGroupRegistry(
        default_scene=scene, forbid_legacy_composite=blender_5x
    )

    captured_nodes = []

    def _render_op(write_still=True, scene=None):
        if render_error is not None:
            raise render_error
        target = next((s for s in scenes_reg if s.name == scene), scenes_reg[0])
        tree = getattr(target, "compositing_node_group", None) or getattr(target, "node_tree", None)
        if tree is not None:
            captured_nodes.extend(tree.nodes)
        with open(target.render.filepath, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\nFAKE")

    bpy_mod = types.ModuleType("bpy")
    bpy_mod.app = types.SimpleNamespace(background=True)
    bpy_mod.data = types.SimpleNamespace(scenes=scenes_reg, node_groups=node_groups_reg, objects={})
    bpy_mod.ops = types.SimpleNamespace(
        render=types.SimpleNamespace(
            render=_render_op,
            opengl=types.SimpleNamespace(poll=lambda: False),
        )
    )

    mathutils_mod = types.ModuleType("mathutils")
    mathutils_mod.Vector = lambda vals: vals

    sys.modules["bpy"] = bpy_mod
    sys.modules["mathutils"] = mathutils_mod
    sys.modules[pkg_name] = pkg_mod
    sys.modules[f"{pkg_name}.camera_sync"] = cam_mod

    spec = importlib.util.spec_from_file_location(
        f"{pkg_name}.render_passes", addon_dir / "render_passes.py"
    )
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules[f"{pkg_name}.render_passes"] = mod
    spec.loader.exec_module(mod)

    @contextlib.contextmanager
    def _temp_override(**_kwargs):
        yield

    context = types.SimpleNamespace(
        scene=scene,
        view_layer=scene.view_layers[0],
        temp_override=_temp_override,
    )
    return mod, bpy_mod, context, scene, captured_nodes


class TestBlenderDepthPass(unittest.TestCase):
    def test_blender_4x_depth_pass_binds_temp_scene_and_preserves_live_graph(self):
        mod, bpy_mod, context, scene, captured_nodes = _load_render_passes()
        orig_nodes = list(scene.node_tree.nodes)
        orig_links = list(scene.node_tree.links)

        b64 = mod._capture_depth_pass(context, scene, 64, 64)
        self.assertEqual(base64.b64decode(b64), b"\x89PNG\r\n\x1a\nFAKE")

        rl = next(n for n in captured_nodes if n.bl_idname == "CompositorNodeRLayers")
        self.assertIsNot(rl.scene, scene)
        self.assertEqual(rl.layer, "ViewLayer")
        self.assertEqual(scene.node_tree.nodes, orig_nodes)
        self.assertEqual(scene.node_tree.links, orig_links)
        self.assertTrue(scene.use_nodes)
        self.assertEqual(scene.render.engine, "CYCLES")
        self.assertFalse(scene.render.film_transparent)
        self.assertFalse(context.view_layer.use_pass_z)
        self.assertEqual(list(bpy_mod.data.scenes), [scene])

    def test_blender_4x_depth_pass_preserves_live_node_tree_on_failure(self):
        mod, bpy_mod, context, scene, _ = _load_render_passes(with_depth=False)
        orig_nodes = list(scene.node_tree.nodes)
        orig_links = list(scene.node_tree.links)

        with self.assertRaises(RuntimeError):
            mod._capture_depth_pass(context, scene, 64, 64)

        self.assertEqual(scene.node_tree.nodes, orig_nodes)
        self.assertEqual(scene.node_tree.links, orig_links)
        self.assertTrue(scene.use_nodes)
        self.assertEqual(list(bpy_mod.data.scenes), [scene])

    def test_blender_4x_depth_pass_cleans_temp_scene_on_render_error(self):
        mod, bpy_mod, context, scene, _ = _load_render_passes(
            render_error=RuntimeError("render boom")
        )
        orig_nodes = list(scene.node_tree.nodes)
        orig_links = list(scene.node_tree.links)

        with self.assertRaisesRegex(RuntimeError, "render boom"):
            mod._capture_depth_pass(context, scene, 64, 64)

        self.assertEqual(scene.node_tree.nodes, orig_nodes)
        self.assertEqual(scene.node_tree.links, orig_links)
        self.assertEqual(list(bpy_mod.data.scenes), [scene])

    def test_blender_5x_depth_pass_uses_node_group_output_and_restores_group(self):
        mod, bpy_mod, context, scene, captured_nodes = _load_render_passes(blender_5x=True)
        prev_group = object()
        scene.compositing_node_group = prev_group

        b64 = mod._capture_depth_pass(context, scene, 64, 64)
        self.assertEqual(base64.b64decode(b64), b"\x89PNG\r\n\x1a\nFAKE")

        self.assertIs(scene.compositing_node_group, prev_group)
        self.assertEqual(dict(bpy_mod.data.node_groups), {})
        self.assertTrue(any(n.bl_idname == "NodeGroupOutput" for n in captured_nodes))
        self.assertFalse(context.view_layer.use_pass_z)
        self.assertEqual(scene.render.engine, "CYCLES")

    def test_shadow_ao_and_emission_passes_preserve_live_tree(self):
        mod, bpy_mod, context, scene, captured_nodes = _load_render_passes(blender_5x=True)
        prev_group = object()
        scene.compositing_node_group = prev_group

        ao_b64 = mod._capture_shadow_ao_pass(context, scene, 64, 64)
        emit_b64 = mod._capture_emission_pass(context, scene, 64, 64)
        self.assertEqual(base64.b64decode(ao_b64), b"\x89PNG\r\n\x1a\nFAKE")
        self.assertEqual(base64.b64decode(emit_b64), b"\x89PNG\r\n\x1a\nFAKE")
        self.assertIs(scene.compositing_node_group, prev_group)
        self.assertEqual(dict(bpy_mod.data.node_groups), {})
        self.assertTrue(any(n.bl_idname == "NodeGroupOutput" for n in captured_nodes))
        self.assertFalse(context.view_layer.use_pass_ambient_occlusion)
        self.assertFalse(context.view_layer.use_pass_emit)

    def test_holdout_collection_split_and_ref_plane_guard_restore_flags(self):
        mod, bpy_mod, context, scene, _ = _load_render_passes()
        bg_lc = types.SimpleNamespace(
            exclude=False,
            is_visible=True,
            holdout=False,
            collection=types.SimpleNamespace(
                name="BG_Room", all_objects=[types.SimpleNamespace(name="Wall")]
            ),
        )
        fg_lc = types.SimpleNamespace(
            exclude=False,
            is_visible=True,
            holdout=False,
            collection=types.SimpleNamespace(
                name="FG_Text", all_objects=[types.SimpleNamespace(name="Sign")]
            ),
        )
        ref_only_lc = types.SimpleNamespace(
            exclude=False,
            is_visible=True,
            holdout=False,
            collection=types.SimpleNamespace(
                name="SaierCard", all_objects=[types.SimpleNamespace(name="Saier_RefPlane")]
            ),
        )
        context.view_layer.layer_collection.children = [bg_lc, fg_lc, ref_only_lc]
        ref_plane = types.SimpleNamespace(
            name="Saier_RefPlane",
            hide_viewport=False,
            hide_render=False,
            visible_camera=True,
            visible_shadow=False,
        )
        bpy_mod.data.objects["Saier_RefPlane"] = ref_plane

        passes, _ = mod.capture_passes(
            context,
            capture_mode="RENDER",
            max_dim=64,
            include_shaded=False,
            include_lineart=False,
            include_depth=False,
            split_collections=True,
            use_holdout_collections=True,
            ref_plane_cast_shadow=True,
        )
        self.assertEqual(len(passes), 2)
        self.assertEqual(passes[0]["slot_name"], "col:BG_Room")
        self.assertFalse(passes[0]["insert_above_active"])
        self.assertEqual(passes[1]["slot_name"], "col:FG_Text")
        self.assertTrue(passes[1]["insert_above_active"])
        self.assertFalse(bg_lc.holdout)
        self.assertFalse(fg_lc.holdout)
        self.assertFalse(bg_lc.exclude)
        self.assertFalse(fg_lc.exclude)
        self.assertTrue(ref_plane.visible_camera)
        self.assertFalse(ref_plane.visible_shadow)

    def test_orbited_viewport_with_depth_forces_camera_render_for_shaded(self):
        mod, bpy_mod, context, scene, _ = _load_render_passes(blender_5x=True)
        bpy_mod.app.background = False
        fake_space = types.SimpleNamespace(lens=50.0)
        fake_rv3d = types.SimpleNamespace(view_perspective="PERSP")
        mod.find_active_view3d = lambda _ctx: (fake_space, fake_rv3d)

        opengl_calls = 0

        class _FailOpenGL:
            @staticmethod
            def poll():
                return True

            def __call__(self, write_still=True):
                nonlocal opengl_calls
                opengl_calls += 1
                raise AssertionError(
                    "opengl should not run when viewport differs from camera with depth enabled"
                )

        bpy_mod.ops.render.opengl = _FailOpenGL()

        self.assertFalse(
            mod.resolve_capture_uses_opengl(context, "VIEWPORT", include_depth=True)
        )
        passes, _ = mod.capture_passes(
            context,
            capture_mode="VIEWPORT",
            max_dim=64,
            include_shaded=True,
            include_lineart=False,
            include_depth=True,
            split_collections=False,
        )
        self.assertEqual(opengl_calls, 0)
        self.assertEqual([p["kind"] for p in passes], ["shaded", "depth"])

        # When already looking through the scene Camera, VIEWPORT + depth keeps OpenGL enabled.
        fake_rv3d.view_perspective = "CAMERA"
        self.assertTrue(
            mod.resolve_capture_uses_opengl(context, "VIEWPORT", include_depth=True)
        )

        # Viewport-local camera distinct from scene.camera must force camera render.
        fake_space.use_local_camera = True
        fake_space.camera = object()
        self.assertFalse(
            mod.resolve_capture_uses_opengl(context, "VIEWPORT", include_depth=True)
        )
        fake_space.camera = scene.camera
        self.assertTrue(
            mod.resolve_capture_uses_opengl(context, "VIEWPORT", include_depth=True)
        )

    def test_shifted_camera_frustum_uses_view_frame_asymmetrically(self):
        mod, _, context, scene, _ = _load_render_passes(blender_5x=True)

        class _Vec3:
            def __init__(self, vals):
                self.x, self.y, self.z = float(vals[0]), float(vals[1]), float(vals[2])

        class _TranslateMat:
            def __init__(self, tx: float, ty: float, tz: float):
                self.translation = _Vec3((tx, ty, tz))
                self._t = (tx, ty, tz)

            def __matmul__(self, v: _Vec3) -> _Vec3:
                return _Vec3((v.x + self._t[0], v.y + self._t[1], v.z + self._t[2]))

            def inverted(self):
                return _TranslateMat(-self._t[0], -self._t[1], -self._t[2])

        mod.Vector = _Vec3
        # Shifted far right: at z=-1, visible X spans [0.5, 1.5], Y spans [-0.5, 0.5].
        shifted_frame = [
            _Vec3((0.5, -0.5, -1.0)),
            _Vec3((1.5, -0.5, -1.0)),
            _Vec3((1.5, 0.5, -1.0)),
            _Vec3((0.5, 0.5, -1.0)),
        ]
        scene.camera = types.SimpleNamespace(
            type="CAMERA",
            matrix_world=_TranslateMat(0.0, 0.0, 0.0),
            data=types.SimpleNamespace(
                type="PERSP",
                clip_start=0.1,
                clip_end=100.0,
                view_frame=lambda scene=None: shifted_frame,
            ),
        )
        cube_corners = [
            (sx, sy, sz)
            for sx in (-0.5, 0.5)
            for sy in (-0.5, 0.5)
            for sz in (-0.5, 0.5)
        ]
        # Centered at x=10, z=-10 -> x/d = 1.0 is INSIDE shifted [0.5, 1.5]!
        in_shifted = types.SimpleNamespace(
            name="ShiftedIn",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(10.0, 0.0, -10.0),
            bound_box=cube_corners,
        )
        # Centered at x=0, z=-40 -> x/d in [-0.0125, 0.0125] is OUTSIDE shifted [0.5, 1.5]!
        out_center = types.SimpleNamespace(
            name="CenterOutsideShift",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(0.0, 0.0, -40.0),
            bound_box=cube_corners,
        )
        scene.objects = [in_shifted, out_center]
        self.assertEqual(mod.compute_frustum_depth_range(context, scene), (9.5, 10.5))

    def test_shifted_portrait_auto_fallback_matches_blender_sensor_fit(self):
        mod, _, context, scene, _ = _load_render_passes(blender_5x=True)

        class _Vec3:
            def __init__(self, vals):
                self.x, self.y, self.z = float(vals[0]), float(vals[1]), float(vals[2])

        class _TranslateMat:
            def __init__(self, tx: float, ty: float, tz: float):
                self.translation = _Vec3((tx, ty, tz))
                self._t = (tx, ty, tz)

            def __matmul__(self, v: _Vec3) -> _Vec3:
                return _Vec3((v.x + self._t[0], v.y + self._t[1], v.z + self._t[2]))

            def inverted(self):
                return _TranslateMat(-self._t[0], -self._t[1], -self._t[2])

        mod.Vector = _Vec3
        scene.render.resolution_x = 500
        scene.render.resolution_y = 1000
        scene.render.pixel_aspect_x = 1.0
        scene.render.pixel_aspect_y = 1.0
        # Portrait sensor_fit="AUTO" with shift_x=0.4, shift_y=0.2 (no view_frame helper):
        # matches live Blender 5.3 bounds x/d in [0.108, 0.468], y/d in [-0.216, 0.504].
        scene.camera = types.SimpleNamespace(
            type="CAMERA",
            matrix_world=_TranslateMat(0.0, 0.0, 0.0),
            data=types.SimpleNamespace(
                type="PERSP",
                lens=50.0,
                sensor_width=36.0,
                sensor_height=24.0,
                sensor_fit="AUTO",
                shift_x=0.4,
                shift_y=0.2,
                clip_start=0.1,
                clip_end=100.0,
            ),
        )
        cube_corners = [
            (sx, sy, sz)
            for sx in (-0.25, 0.25)
            for sy in (-0.25, 0.25)
            for sz in (-0.25, 0.25)
        ]
        # Inside [0.108, 0.468] x [-0.216, 0.504] at z=-10 -> x=3.0 (0.30), y=4.0 (0.40).
        in_portrait = types.SimpleNamespace(
            name="PortraitFramed",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(3.0, 4.0, -10.0),
            bound_box=cube_corners,
        )
        # At x=-1.0, z=-40 -> OUTSIDE shifted portrait [0.108, 0.468].
        off_portrait = types.SimpleNamespace(
            name="PortraitOffscreen",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(-2.0, 0.0, -40.0),
            bound_box=cube_corners,
        )
        scene.objects = [in_portrait, off_portrait]
        self.assertEqual(mod.compute_frustum_depth_range(context, scene), (9.75, 10.25))

    def test_frustum_depth_range_excludes_off_camera_meshes(self):
        mod, bpy_mod, context, scene, captured_nodes = _load_render_passes(blender_5x=True)

        class _Vec3:
            def __init__(self, vals):
                self.x, self.y, self.z = float(vals[0]), float(vals[1]), float(vals[2])

        class _TranslateMat:
            def __init__(self, tx: float, ty: float, tz: float):
                self.translation = _Vec3((tx, ty, tz))
                self._t = (tx, ty, tz)

            def __matmul__(self, v: _Vec3) -> _Vec3:
                return _Vec3((v.x + self._t[0], v.y + self._t[1], v.z + self._t[2]))

            def inverted(self):
                return _TranslateMat(-self._t[0], -self._t[1], -self._t[2])

        mod.Vector = _Vec3
        scene.camera = types.SimpleNamespace(
            type="CAMERA",
            matrix_world=_TranslateMat(0.0, 0.0, 0.0),
            data=types.SimpleNamespace(
                type="PERSP",
                lens=50.0,
                sensor_width=36.0,
                sensor_height=24.0,
                sensor_fit="HORIZONTAL",
                clip_start=0.1,
                clip_end=100.0,
            ),
        )
        cube_corners = [
            (sx, sy, sz)
            for sx in (-0.5, 0.5)
            for sy in (-0.5, 0.5)
            for sz in (-0.5, 0.5)
        ]
        # In-frustum mesh sits at z in [-10.5, -5.5] -> depth in [5.5, 10.5].
        in_view = types.SimpleNamespace(
            name="HeroMesh",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(0.0, 0.0, -8.0),
            bound_box=[
                (c[0], c[1], c[2] * 5.0) for c in cube_corners
            ],
        )
        # Far behind camera / way off to the right at x=50, d=1..50 must be culled!
        off_cam = types.SimpleNamespace(
            name="OffCameraProp",
            type="MESH",
            hide_render=False,
            matrix_world=_TranslateMat(50.0, 0.0, -40.0),
            bound_box=cube_corners,
        )
        scene.objects = [in_view, off_cam]

        depth_range = mod.compute_frustum_depth_range(context, scene)
        self.assertEqual(depth_range, (5.5, 10.5))

        bpy_mod.data.objects["Saier_RefPlane"] = types.SimpleNamespace(
            matrix_world=_TranslateMat(0.0, 0.0, -8.0)
        )
        norm = mod.compute_ref_plane_depth_norm(context)
        self.assertAlmostEqual(norm, 0.5, places=5)

        mod.capture_passes(
            context,
            capture_mode="RENDER",
            max_dim=64,
            include_shaded=False,
            include_lineart=False,
            include_depth=True,
            split_collections=False,
        )
        map_nodes = [n for n in captured_nodes if n.bl_idname == "ShaderNodeMapRange"]
        self.assertEqual(len(map_nodes), 1)
        self.assertAlmostEqual(map_nodes[0].inputs[1].default_value, 5.5)
        self.assertAlmostEqual(map_nodes[0].inputs[2].default_value, 10.5)


if __name__ == "__main__":
    unittest.main()
