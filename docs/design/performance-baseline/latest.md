---
title: Performance Baseline Latest
---

# Performance Baseline Latest

Generated: `2026-12-25T02:18:23.390Z`

User agent: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/161.0.8219.4 Safari/537.36`

Device pixel ratio: `1`

Run command: `pnpm perf:baseline`

![Performance baseline screenshot](./latest.png)

## Summary

| Case                           |  Dabs | Duration |   Raster | Upload |        P50 / P95 |  Dabs/s | Tiles | Uploads | TexNew |  Surface |     Undo |    Total | Stable Drift |
| ------------------------------ | ----: | -------: | -------: | -----: | ---------------: | ------: | ----: | ------: | -----: | -------: | -------: | -------: | -----------: |
| 1024 x 1024                    | 13168 | 169.2 ms | 126.5 ms | 1.8 ms |   4.90 / 6.90 ms | 77825.1 |     4 |     128 |      4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |          0 B |
| 4096 x 4096                    | 13168 | 158.4 ms | 129.3 ms | 0.9 ms |   4.90 / 5.80 ms | 83131.3 |     4 |     128 |      4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |          0 B |
| 4096 x 4096 (128px)            |  1453 | 172.1 ms | 148.6 ms | 0.6 ms | 10.70 / 12.00 ms |  8442.8 |    22 |     164 |     22 | 11.0 MiB | 82.0 MiB | 93.0 MiB |     65.0 MiB |
| 4096 x 4096 (Smudge 64px)      |  2300 | 193.7 ms | 110.6 ms | 0.9 ms | 11.60 / 17.80 ms | 11874.0 |    14 |     113 |     14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |     42.5 MiB |
| 4096 x 4096 (128px WASM)       |  1453 |  96.3 ms |  72.2 ms | 1.0 ms |  5.70 / 10.70 ms | 15088.3 |    22 |     165 |     22 | 11.0 MiB | 82.0 MiB | 93.0 MiB |     65.0 MiB |
| 4096 x 4096 (Smudge 64px WASM) |  2300 | 191.7 ms | 136.3 ms | 0.5 ms | 11.80 / 14.00 ms | 11997.9 |    14 |     113 |     14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |     42.5 MiB |

## 1024 x 1024 Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          4 |     4 | 2.00 MiB | 8.00 MiB | 10.0 MiB |
|       8 |          8 |     4 | 2.00 MiB | 16.0 MiB | 18.0 MiB |
|      12 |         12 |     4 | 2.00 MiB | 24.0 MiB | 26.0 MiB |
|      16 |         16 |     4 | 2.00 MiB | 32.0 MiB | 34.0 MiB |
|      20 |         20 |     4 | 2.00 MiB | 40.0 MiB | 42.0 MiB |
|      24 |         24 |     4 | 2.00 MiB | 48.0 MiB | 50.0 MiB |
|      28 |         25 |     4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |
|      32 |         25 |     4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |

## 4096 x 4096 Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          4 |     4 | 2.00 MiB | 8.00 MiB | 10.0 MiB |
|       8 |          8 |     4 | 2.00 MiB | 16.0 MiB | 18.0 MiB |
|      12 |         12 |     4 | 2.00 MiB | 24.0 MiB | 26.0 MiB |
|      16 |         16 |     4 | 2.00 MiB | 32.0 MiB | 34.0 MiB |
|      20 |         20 |     4 | 2.00 MiB | 40.0 MiB | 42.0 MiB |
|      24 |         24 |     4 | 2.00 MiB | 48.0 MiB | 50.0 MiB |
|      28 |         25 |     4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |
|      32 |         25 |     4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |

## 4096 x 4096 (128px) Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          4 |    14 | 7.00 MiB | 21.0 MiB | 28.0 MiB |
|       8 |          8 |    16 | 8.00 MiB | 41.0 MiB | 49.0 MiB |
|      12 |         12 |    19 | 9.50 MiB | 61.0 MiB | 70.5 MiB |
|      16 |         16 |    22 | 11.0 MiB | 82.0 MiB | 93.0 MiB |

## 4096 x 4096 (Smudge 64px) Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          5 |     7 | 3.50 MiB | 17.5 MiB | 21.0 MiB |
|       8 |          9 |    11 | 5.50 MiB | 31.0 MiB | 36.5 MiB |
|      12 |         13 |    12 | 6.00 MiB | 45.0 MiB | 51.0 MiB |
|      16 |         17 |    14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |

## 4096 x 4096 (128px WASM) Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          4 |    14 | 7.00 MiB | 21.0 MiB | 28.0 MiB |
|       8 |          8 |    16 | 8.00 MiB | 41.0 MiB | 49.0 MiB |
|      12 |         12 |    19 | 9.50 MiB | 61.0 MiB | 70.5 MiB |
|      16 |         16 |    22 | 11.0 MiB | 82.0 MiB | 93.0 MiB |

## 4096 x 4096 (Smudge 64px WASM) Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          5 |     7 | 3.50 MiB | 17.5 MiB | 21.0 MiB |
|       8 |          9 |    11 | 5.50 MiB | 31.0 MiB | 36.5 MiB |
|      12 |         13 |    12 | 6.00 MiB | 45.0 MiB | 51.0 MiB |
|      16 |         17 |    14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |
