# Saier Painting Benchmark — Latest Summary (`avatar-chibi-v1`, Pilot `N=1`)

- **Pricing Snapshot**: `2026-12-09` (`1 USD = 7.00 CNY`)
- **Cohort Note**: Round 1 (`codex` / `agy`) and Round 2+ (`dsh + magpie`) are labeled by harness; legacy runs without token breakdowns show `N/A` rather than fabricated costs.

| Model                         | Cohort / Harness          | Time |  Ops (Pts)   | Layers |    Tokens     | Est. USD (X) | Est. CNY (Douyin) | Live vs Replay MAE (Full / FG) |       Audit       |
| :---------------------------- | :------------------------ | :--: | :----------: | :----: | :-----------: | :----------: | :---------------: | :----------------------------: | :---------------: |
| **Hy4 (high)**                | `pilot-dsh` (`dsh`)       | 304s | 266 (6,952)  |  15L   |     1.33M     |     N/A      |        N/A        |          0.66 / 0.92           |      ✅ PASS      |
| **Claude Opus 5.5 (high)**    | `round1-legacy` (`agy`)   | 328s | 183 (4,402)  |  15L   |      N/A      |     N/A      |        N/A        |          0.66 / 0.79           |      ✅ PASS      |
| **Hy4 Flash (high)**          | `pilot-dsh` (`dsh`)       | 333s | 184 (4,063)  |  17L   |     2.74M     |     N/A      |        N/A        |          0.66 / 0.79           |      ✅ PASS      |
| **DeepSeek-V4.1-Flash (max)** | `pilot-dsh` (`dsh`)       | 394s | 235 (5,172)  |  16L   |     2.24M     |    ~$0.05    |      ~¥0.35       |          0.67 / 0.85           |      ✅ PASS      |
| **DeepSeek-V4-Pro (xhigh)**   | `round2-cn-dsh` (`dsh`)   | 436s | 126 (3,443)  |  14L   |     1.53M     |     N/A      |        N/A        |          0.52 / 0.70           |      ✅ PASS      |
| **MiniMax-M4 (max)**          | `round2-cn-dsh` (`dsh`)   | 470s | 219 (5,971)  |  15L   |     2.67M     |    ~$0.40    |      ~¥2.79       |          0.58 / 0.65           |      ✅ PASS      |
| **GPT-6.2-Sol (xhigh)**       | `round1-legacy` (`codex`) | 535s | 351 (27,654) |  15L   | 72.5k (total) |     N/A      |        N/A        |          0.72 / 0.80           |      ✅ PASS      |
| **Gemini 4 Hydrogen (xhigh)** | `round1-legacy` (`agy`)   | 562s | 228 (6,445)  |  16L   |      N/A      |     N/A      |        N/A        |          1.23 / 1.61           |      ✅ PASS      |
| **GLM-5.4 (max)**             | `round2-cn-dsh` (`dsh`)   | 588s |    0 (0)     |   0L   |    936.7k     |    ~$0.54    |      ~¥3.77       |              N/A               |      ❌ FAIL      |
| **Gemini 4 Neon (xhigh)**     | `round1-legacy` (`agy`)   | 654s | 260 (6,338)  |  15L   |      N/A      |     N/A      |        N/A        |          1.13 / 1.41           |      ✅ PASS      |
| **GLM-5.4 (high)**            | `round2-cn-dsh` (`dsh`)   | 672s | 224 (7,021)  |  17L   |     1.19M     |    ~$0.65    |      ~¥4.57       |          0.44 / 0.51           |      ✅ PASS      |
| **GPT-6.2-Astra (xhigh)**     | `round1-legacy` (`codex`) | 688s | 543 (18,000) |  15L   | 64.2k (total) |     N/A      |        N/A        |          0.66 / 0.75           |      ✅ PASS      |
| **MiMo-V2.6-Pro (max)**       | `round2-cn-dsh` (`dsh`)   | 720s |    0 (0)     |   0L   |    498.9k     |    ~$0.08    |      ~¥0.53       |              N/A               | ❌ FAIL (timeout) |
| **MiMo-V2.6-Pro (high)**      | `round2-cn-dsh` (`dsh`)   | 720s |    0 (0)     |   0L   |    449.9k     |    ~$0.06    |      ~¥0.40       |              N/A               | ❌ FAIL (timeout) |
| **Kimi-K3.1-Pro (max)**       | `round2-cn-dsh` (`dsh`)   | 720s | 163 (5,665)  |  15L   |    989.1k     |    ~$0.53    |      ~¥3.73       |          1.13 / 1.30           | ✅ PASS (timeout) |
| **Gemini 4 Carbon (high)**    | `round1-legacy` (`agy`)   | 728s | 209 (5,999)  |  15L   |      N/A      |     N/A      |        N/A        |          1.58 / 1.89           | ✅ PASS (timeout) |
