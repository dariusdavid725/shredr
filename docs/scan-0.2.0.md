# Shredr 0.2.0 scan measurements

Local Windows release builds, 13 December 2026. A stable folder outside the build tree held a copy of package.json, package-lock.json, Cargo.toml and node_modules plus 200 synthetic Tauri build directories with 20 JavaScript files each. Total inventory was 9,263 files and 822 directories. Each CLI configuration had one warm-up and nine measured runs in rotating thread order with scripts/compare-scan.ps1. Times are internal scan medians in milliseconds. Each experiment used the diagnostic build as its starting point.

| CLI configuration | Auto | 4 workers | 8 workers |
| --- | ---: | ---: | ---: |
| Before diagnostics | 11.37 | 13.00 | 9.14 |
| Diagnostics only | 13.27 | 14.39 | 10.41 |
| Local file counts | 12.32 | 14.28 | 10.12 |
| Deferred name conversion | 12.19 | 14.06 | 10.60 |
| Group directories with fewer than four children | 16.93 | 16.71 | 14.57 |
| Final build | 12.98 | 14.48 | 10.50 |

The final automatic scan cost 1.61 ms more than the original. The final build keeps local counts and deferred name conversion. Small-directory grouping was slower and was discarded. Reports matched across variants after excluding the scan ID, timing fields, schema version and added diagnostics. Each individual configuration also compared diagnostics across runs. The project remained Caution for node_modules and Blocked for target.

A separate in-process test using the core scan API repeated the same fixture nine times after warm-up. Fresh versus reused Rayon pools measured 11.16 versus 10.14 ms on automatic settings, 14.45 versus 13.79 ms with four workers and 9.76 versus 9.60 ms with eight. The desktop now reuses workers. An instrumented build measured about 185 ms of cumulative worker time in directory loops, including roughly 2 ms of metadata stamping, and 2 ms of artifact evidence checks including manifest reads. Overlapping workers and instrumentation overhead make these numbers unsuitable for addition to elapsed times.

A separate nine-run scan of the working repository found 19,670 files in 3,877 directories. Median times were 49.85 ms on auto, 49.11 with four workers, 36.10 with eight and 47.63 with twelve. This is a different dataset. Only one local volume was available. No cold-cache, SSD versus HDD or million-file comparisons were made. Automatic worker selection remains the default.
