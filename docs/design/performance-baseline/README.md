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

Common commands:

```bash
# Regenerate memory-report.md from memory-comparison.json
pnpm perf:memory --report

# Sample a live process RSS / Working Set over 10s and save to the report
pnpm perf:memory --sample-process saier-studio --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save

# Measure Saier Studio headless self-check peak RSS (macOS/Linux)
pnpm perf:memory --run-saier-self-check --save
```
