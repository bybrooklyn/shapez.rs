# PERFORMANCE

Benchmark methodology and measurements (SPEC §26). Performance work is ongoing
from early phases; this file records baselines and optimization history as they
are gathered.

## Methodology (planned)

- Reproducible baselines against the pinned upstream (run under Node, same
  seeds and input sequences as the differential harness).
- Metrics: sim ticks/s, per-tick time, max sustainable factory size, conveyor /
  machine / wire throughput, frame time + percentiles, GPU/CPU utilization,
  memory, startup, save load/write time, executable size, compressed WASM size.
- Workloads from tiny factories to synthetic stress tests with millions of
  elements. Single- vs multi-threaded measured separately.
- Tooling: Criterion for micro/throughput benchmarks; flamegraphs, allocation
  profiling and GPU timing for bottleneck analysis.

## Current measurements

None yet — the simulation loop is not built. The shape model is `Copy` and
allocation-free by construction (no per-shape heap allocation on belts), which
is the first relevant SPEC §10/§11 constraint; throughput benchmarks will follow
once items and belts exist.

## Optimization history

- *(none yet)*
