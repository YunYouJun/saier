---
title: Performance Baseline Latest
---

# Performance Baseline Latest

Generated: `2026-12-22T07:44:04.034Z`

User agent: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/161.0.8219.4 Safari/537.36`

Device pixel ratio: `1`

Run command: `pnpm perf:baseline`

![Performance baseline screenshot](./latest.png)

## Summary

| Case                           |  Dabs | Duration |   Raster | Upload |        P50 / P95 |  Dabs/s | Tiles | Uploads | TexNew |  Surface |     Undo |    Total | Stable Drift |
| ------------------------------ | ----: | -------: | -------: | -----: | ---------------: | ------: | ----: | ------: | -----: | -------: | -------: | -------: | -----------: |
| 1024 x 1024                    | 13168 | 368.9 ms | 317.8 ms | 2.1 ms | 10.80 / 13.50 ms | 35695.3 |     4 |     128 |      4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |          0 B |
| 4096 x 4096                    | 13168 | 349.5 ms | 308.9 ms | 1.3 ms | 10.40 / 12.90 ms | 37676.7 |     4 |     128 |      4 | 2.00 MiB | 50.0 MiB | 52.0 MiB |          0 B |
| 4096 x 4096 (128px)            |  1453 | 452.4 ms | 419.3 ms | 2.2 ms | 27.90 / 32.10 ms |  3211.8 |    22 |     162 |     21 | 10.8 MiB | 82.0 MiB | 92.8 MiB |     65.0 MiB |
| 4096 x 4096 (Smudge 64px)      |  2300 | 443.4 ms | 230.0 ms | 2.0 ms | 27.20 / 33.60 ms |  5187.2 |    14 |     113 |     14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |     42.5 MiB |
| 4096 x 4096 (128px WASM)       |  1453 | 261.3 ms | 231.0 ms | 3.0 ms | 15.70 / 20.60 ms |  5560.7 |    22 |     162 |     21 | 10.8 MiB | 82.0 MiB | 92.8 MiB |     65.0 MiB |
| 4096 x 4096 (Smudge 64px WASM) |  2300 | 215.4 ms | 151.2 ms | 1.4 ms | 13.50 / 16.00 ms | 10677.8 |    14 |     113 |     14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |     42.5 MiB |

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
|       4 |          4 |    14 | 6.75 MiB | 21.0 MiB | 27.8 MiB |
|       8 |          8 |    16 | 7.75 MiB | 41.0 MiB | 48.8 MiB |
|      12 |         12 |    19 | 9.25 MiB | 61.0 MiB | 70.3 MiB |
|      16 |         16 |    22 | 10.8 MiB | 82.0 MiB | 92.8 MiB |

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
|       4 |          4 |    14 | 6.75 MiB | 21.0 MiB | 27.8 MiB |
|       8 |          8 |    16 | 7.75 MiB | 41.0 MiB | 48.8 MiB |
|      12 |         12 |    19 | 9.25 MiB | 61.0 MiB | 70.3 MiB |
|      16 |         16 |    22 | 10.8 MiB | 82.0 MiB | 92.8 MiB |

## 4096 x 4096 (Smudge 64px WASM) Stability Samples

| Strokes | Undo Count | Tiles |  Surface |     Undo |    Total |
| ------: | ---------: | ----: | -------: | -------: | -------: |
|       4 |          5 |     7 | 3.50 MiB | 17.5 MiB | 21.0 MiB |
|       8 |          9 |    11 | 5.50 MiB | 31.0 MiB | 36.5 MiB |
|      12 |         13 |    12 | 6.00 MiB | 45.0 MiB | 51.0 MiB |
|      16 |         17 |    14 | 7.00 MiB | 56.5 MiB | 63.5 MiB |
