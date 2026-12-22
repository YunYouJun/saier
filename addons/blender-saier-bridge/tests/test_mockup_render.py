"""Pure-Python unit tests for procedural 3D mockup renderer helpers."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import sys
import unittest


def _load_mockup_module():
    mod_path = Path(__file__).resolve().parent.parent / "mockup_render.py"
    spec = importlib.util.spec_from_file_location("saier_mockup_render", mod_path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules["saier_mockup_render"] = mod
    spec.loader.exec_module(mod)
    return mod


mockup = _load_mockup_module()


class TestMockupRenderHelpers(unittest.TestCase):
    def test_normalize_job_config_clamps_and_defaults(self):
        cfg = mockup.normalize_job_config(
            {
                "front_color": " /tmp/front.png ",
                "output_path": "/tmp/out.mp4",
                "template": "invalid_template",
                "output_mode": "turntable_mp4",
                "foil_finish": "rose_gold",
                "paper_stock": "textured_cotton",
                "aspect_ratio": 9.9,
                "fold_angle_deg": 240.0,
                "width": 961,
                "height": 719,
                "fps": 120,
                "duration_sec": 30.0,
            }
        )
        self.assertEqual(cfg["template"], "folded_card")
        self.assertEqual(cfg["foil_finish"], "rose_gold")
        self.assertEqual(cfg["paper_stock"], "textured_cotton")
        self.assertEqual(cfg["aspect_ratio"], 4.0)
        self.assertEqual(cfg["fold_angle_deg"], 150.0)
        # MP4 dimensions forced even for H.264 compatibility.
        self.assertEqual(cfg["width"], 960)
        self.assertEqual(cfg["height"], 718)
        self.assertEqual(cfg["fps"], 60)
        self.assertEqual(cfg["duration_sec"], 12.0)

    def test_normalize_job_config_requires_front_and_output(self):
        with self.assertRaises(ValueError):
            mockup.normalize_job_config({"output_path": "/tmp/out.png"})
        with self.assertRaises(ValueError):
            mockup.normalize_job_config({"front_color": "/tmp/front.png"})

    def test_foil_and_paper_presets(self):
        gold = mockup.resolve_foil_color("gold")
        silver = mockup.resolve_foil_color("silver")
        self.assertGreater(gold[0], gold[2])
        self.assertAlmostEqual(silver[0], silver[1], delta=0.05)

        cotton = mockup.resolve_paper_stock("textured_cotton")
        glossy = mockup.resolve_paper_stock("glossy_coated")
        self.assertGreater(cotton["roughness"], glossy["roughness"])
        self.assertGreater(glossy["coat"], cotton["coat"])

    def test_engine_and_video_mode_compat(self):
        self.assertEqual(
            mockup.select_render_engine(["BLENDER_EEVEE_NEXT", "CYCLES"]),
            "BLENDER_EEVEE_NEXT",
        )
        self.assertEqual(
            mockup.select_render_engine(["BLENDER_EEVEE"]),
            "BLENDER_EEVEE",
        )
        self.assertEqual(
            mockup.select_render_engine(["CYCLES"]),
            "CYCLES",
        )
        self.assertEqual(
            mockup.configure_video_output_plan(True),
            {"media_type": "VIDEO"},
        )
        self.assertEqual(
            mockup.configure_video_output_plan(False),
            {"file_format": "FFMPEG"},
        )

    def test_folded_sheet_profile_symmetry_and_crease(self):
        profile = mockup.compute_folded_sheet_profile(
            aspect_ratio=4.0 / 3.0,
            fold_angle_deg=30.0,
        )
        pts = profile["points"]
        self.assertGreater(len(pts), 20)
        left_x, left_z, left_u, _, _ = pts[0]
        right_x, right_z, right_u, _, _ = pts[-1]
        self.assertAlmostEqual(left_x, -right_x, places=5)
        self.assertAlmostEqual(left_z, right_z, places=5)
        self.assertAlmostEqual(left_u, 0.0, places=5)
        self.assertAlmostEqual(right_u, 1.0, places=5)
        # Outer edges rise above the crease valley.
        mid_z = pts[len(pts) // 2][1]
        self.assertGreater(left_z, mid_z)

    def test_sheet_mesh_mirrors_back_uv_horizontally(self):
        mesh = mockup.build_sheet_mesh_data(aspect_ratio=1.5, fold_angle_deg=24.0)
        self.assertEqual(len(mesh["faces"]), len(mesh["material_indices"]))
        self.assertEqual(len(mesh["uvs"]), len(mesh["faces"]) * 4)

        front_uvs = []
        back_uvs = []
        for idx, mat_idx in enumerate(mesh["material_indices"]):
            quad = mesh["uvs"][idx * 4 : idx * 4 + 4]
            if mat_idx == 0:
                front_uvs.append(quad)
            elif mat_idx == 1:
                back_uvs.append(quad)

        self.assertEqual(len(front_uvs), len(back_uvs))
        self.assertGreater(len(front_uvs), 10)
        # First strip starts at u=0 on front bottom-left, which must map to u=1 on back.
        self.assertAlmostEqual(front_uvs[0][0][0], 0.0, places=5)
        self.assertAlmostEqual(back_uvs[0][1][0], 1.0, places=5)

    def _assert_mesh_valid(self, mesh: dict):
        verts = mesh["vertices"]
        faces = mesh["faces"]
        mat_indices = mesh["material_indices"]
        uvs = mesh["uvs"]
        self.assertGreater(len(verts), 0)
        self.assertGreater(len(faces), 0)
        self.assertEqual(len(faces), len(mat_indices))
        self.assertEqual(sum(len(f) for f in faces), len(uvs))
        for vx, vy, vz in verts:
            self.assertTrue(all(abs(c) < 10.0 for c in (vx, vy, vz)))
        for face in faces:
            for idx in face:
                self.assertGreaterEqual(idx, 0)
                self.assertLess(idx, len(verts))
        for u, v in uvs:
            self.assertGreaterEqual(u, -0.05)
            self.assertLessEqual(u, 1.05)
            self.assertGreaterEqual(v, -0.05)
            self.assertLessEqual(v, 1.05)

    def test_normalize_accepts_new_merch_templates(self):
        for tpl in ("round_badge", "heart_badge", "book_cover"):
            cfg = mockup.normalize_job_config(
                {
                    "front_color": "/tmp/front.png",
                    "output_path": "/tmp/out.png",
                    "template": tpl,
                    "output_mode": "preview_png",
                }
            )
            self.assertEqual(cfg["template"], tpl)

    def test_round_badge_mesh_geometry_and_slots(self):
        mesh = mockup.build_round_badge_mesh_data()
        self._assert_mesh_valid(mesh)
        self.assertAlmostEqual(mesh["width"], mesh["height"], places=4)
        self.assertEqual(set(mesh["material_indices"]), {0, 1, 2})
        # Dome apex rises above +Z
        self.assertGreater(max(v[2] for v in mesh["vertices"]), 0.05)
        self.assertLess(min(v[2] for v in mesh["vertices"]), -0.02)

    def test_heart_badge_mesh_geometry_and_slots(self):
        mesh = mockup.build_heart_badge_mesh_data()
        self._assert_mesh_valid(mesh)
        self.assertGreater(mesh["width"], 0.85)
        self.assertAlmostEqual(mesh["height"], 1.0, places=4)
        self.assertEqual(set(mesh["material_indices"]), {0, 1, 2})
        self.assertGreater(max(v[2] for v in mesh["vertices"]), 0.04)

    def test_book_cover_mesh_wraps_spread_continuously(self):
        mesh = mockup.build_book_cover_mesh_data(aspect_ratio=1.45, spine_ratio=0.06)
        self._assert_mesh_valid(mesh)
        self.assertGreater(mesh["spine_thickness"], 0.04)
        u_values = [u for u, _v in mesh["uvs"]]
        self.assertAlmostEqual(min(u_values), 0.0, places=5)
        self.assertAlmostEqual(max(u_values), 1.0, places=5)


if __name__ == "__main__":
    unittest.main()
