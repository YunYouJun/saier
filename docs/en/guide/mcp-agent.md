---
title: MCP AI Collaboration Guide
---

# MCP AI Collaboration Guide

Saier Studio ships a headless JSON-RPC 2.0 MCP server (`saier-studio mcp-stdio`) so AI tools such as Claude Desktop, Cursor, and Codex CLI can inspect layer structure, capture coordinate-gridded views, and paint lineart, gap-closing fills, or shading proposals on isolated **MVCC shadow branches (`proposal/*`)**.

## 1. Prepare `saier-studio`

Choose any of the following:

1. **Download Prebuilt Headless CLI**: Grab `saier-studio-cli-linux-x86_64.tar.gz` or `saier-studio-cli-windows-x86_64.zip` from [Download Saier Studio](/en/guide/download) and place `saier-studio` on your `PATH`.
2. **Use Installed Desktop Binary** (macOS example): `/Applications/Saier.app/Contents/MacOS/saier-studio`.
3. **Run from Repository Source**: `cargo run -p saier-studio -- mcp-stdio`.

---

## 2. Configure Your MCP Client

### Claude Desktop / Cursor (`mcpServers`)

```json
{
  "mcpServers": {
    "saier-studio": {
      "command": "saier-studio",
      "args": ["mcp-stdio"]
    }
  }
}
```

### Codex CLI (`~/.codex/config.toml`)

```toml
[mcp_servers.saier_studio]
command = "saier-studio"
args = [ "mcp-stdio" ]
```

---

## 3. 21 Native MCP Tools Reference

Defined in [`schemas/mcp-tools.v1.json`](https://github.com/YunYouJun/saier/blob/main/schemas/mcp-tools.v1.json), grouped across four core capabilities:

| Category                | Tools                                                                                                                                                                        | Purpose                                                                                                                                                    |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Inspect**             | `scene_get_outline` / `scene_query_point`                                                                                                                                    | Read layer tree, semantic roles (`LineArt`, `BaseColor`, `Shadow`, etc.), and pixel ownership                                                              |
| **Observe**             | `canvas_capture_view`                                                                                                                                                        | Capture full canvas or cropped high-res ROI PNGs with optional coordinate grid & rulers                                                                    |
| **Branch**              | `proposal_begin` / `proposal_commit` / `proposal_discard`                                                                                                                    | Paint inside isolated `proposal/*` branches with conflict strategies (`FailOnConflict`, `PreferProposal`, `PreferTarget`, `ForkConflictingLayerToAiDraft`) |
| **Act**                 | `layer_mutate` / `vector_draw_strokes` / `vector_erase_intersection` / `smart_flood_fill` / `raster_draw_strokes` / `raster_fill_shape` / `raster_apply_patch`               | Mutate layers, draw vector/raster strokes with `PressureEnvelope`, trim intersections, and run reference-layer gap-closing fills                           |
| **Session & Recording** | `pointer_move` / `project_io` / `history_undo` / `history_redo` / `recording_get_status` / `recording_configure` / `recording_export` / `recording_import` / `batch_execute` | Project save/load, undo/redo, timelapse & unified `.saier.trajectory.json` (`saier.trajectory.v1`) export/import/redraw, and batched atomic commands       |

---

## 4. MVCC Shadow-Branch Workflow

1. **Isolated AI Painting**: The agent opens a `proposal/<id>` branch via `proposal_begin` while the artist's `main` branch remains lock-free and responsive.
2. **Visual Inspection in Studio**: Once proposed, inspect changes in Saier Studio using **translucent overlay** or **split-curtain comparison**.
3. **Non-Destructive Merge or Rollback**:
   - **Accept (`Enter`)**: Commits the proposal as a single semantic transaction onto `main` — reversible with a single `⌘Z` / `Ctrl+Z`.
   - **Conflict Protection**: Tile-level 3-way merge can automatically fork conflicting layers into an `AiDraft` layer so human strokes are never silently overwritten.
   - **Discard (`Esc`)**: Drops the proposal, reclaims orphaned tiles, and keeps timelapse recordings clean.

See [Native Engine Architecture (Rust + wgpu + MCP)](/design/native-engine) for internals.
