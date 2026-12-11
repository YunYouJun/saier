---
title: Performance Baseline
---

# Performance Baseline

Run the tiled backend benchmark explicitly when updating public beta baseline records:

```bash
pnpm perf:baseline
```

The command drives `examples/vue/perf-baseline.html` with Playwright and writes:

- `latest.json` — structured baseline data
- `latest.md` — human-readable report
- `latest.png` — screenshot of the report page

The spec is skipped during normal `pnpm test:e2e` runs unless `SAIER_PERF_BASELINE=1` is set, because throughput and long-session measurements are machine-dependent and slower than smoke tests.

The benchmark records 1024² and 4096² canvases with the tiled backend, including actual painted dab count, dab throughput, allocated tile count, upload count, memory estimates, and repeated-stroke stability samples after undo history reaches capacity.

## Memory Comparison Harness (`pnpm perf:memory`)

To track and compare RSS / Working Set memory footprints across Saier and mainstream painting apps under standardized 4096² scenarios (`S1-idle-4k`, `S2-active-4k-10layers`, `S3-sustained-4k-20layers`), use `scripts/memory-benchmark.mjs`:

- `memory-comparison.json` — structured dataset holding standardized scenario definitions, clearly-labeled community rough reference ranges (`community-estimate`), and recorded measurements (`measured`).
- [`memory-report.md`](./memory-report.md) — generated Markdown summary report.

The 8K headless self-check includes GPU initialization, painting, capture and project I/O. The harness builds the binary before timing it, or it can time a specific prebuilt executable via `--bin`. Record the exact version and shell for each desktop measurement.

Common commands:

```bash
# Regenerate memory-report.md from memory-comparison.json
pnpm perf:memory --report

# Open a blank 4096×4096 canvas, wait 5s, and replace 12345 with the desktop app PID
pnpm perf:memory --sample-process 12345 --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save

# Measure a prebuilt headless binary's 8K self-check peak RSS / Working Set
pnpm perf:memory --run-saier-self-check --bin target/release/saier-studio --save
```
