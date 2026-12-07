---
name: benchmarking
description: "Use when designing, running, or reporting a performance comparison of programs, systems, or algorithms for a paper."
metadata:
  origin: local
---

# Benchmarking

A benchmark is an argument, not a number. Write the claim first, run the
experiment so it can only fail honestly, and keep the raw data.

## 1. Claim First

Before touching the harness, write:

| Field | Example |
| --- | --- |
| Metric | p99 commit latency, ms, fixed 50k ops/s, YCSB-A, 3 regions |
| Hypothesis | Lease-free consensus lowers p99 by >=20% at equal throughput |
| Baselines | Raft+leases, EPaxos, and a single-node strawman |
| Null result | p99 within 5% => the mechanism does not pay for itself |

- One primary metric. Secondary metrics are supporting, not a menu to pick from
  after the run.
- Define the metric exactly: unit, percentile, aggregation, load point, and
  what is included in the timing (network? fsync? client?).
- Always include a **strawman**: single node, no replication, naive algorithm,
  or `-O0` reference. It bounds how much the mechanism can possibly win and
  catches harness bugs. A system that fails to beat the strawman is telling you
  something.
- Pre-register the comparison set and the stopping rule. Adding a baseline after
  seeing results is cherry-picking.

## 2. Fairness

- Same hardware, same NUMA node, same kernel, same toolchain, same flags. Build
  every variant in one `nix develop` shell and record `flake.lock`.
- Same inputs, same dataset version, same seed, same request mix. If inputs
  differ, the comparison is invalid.
- Same optimization level. `-O2` vs `-O3`, or `release` vs `dev`, is a
  confound, not a result.
- Warmup runs are excluded from measurement; report both cold and hot results
  when the target has a cold path (JIT, page cache, connection setup).
- Any timing harness adds overhead: measure it (loop cost, serialization,
  clock resolution) and report it, or use a workload large enough that it is
  under 1% of the measured time.
- Disable dead-code elimination: consume results.

```rust
use std::hint::black_box;

// Wrong: the optimizer can delete the call.
let _ = index.lookup(&key);

// Right: input and output are opaque, the work survives.
let hit = black_box(index.lookup(black_box(&key)));
black_box(hit);
```

- A microbenchmark must exercise the same code path as the real workload.
  Benchmarking a helper that the system calls once per request measures the
  wrong thing.

## 3. Environment

Single machine:

- CPU governor to `performance` (`cpupower frequency-set -g performance`),
  record turbo and thermal state. On a laptop or shared box, state that the
  machine throttled or that results are relative only.
- Pin with `taskset -c 0-3` or `numactl --cpunodebind=0 --membind=0`; record the
  affinity in the JSON.
- Disable or account for noisy neighbors: containers, background builds, index
  daemons, other agents. Check `uptime`/`top` before and after.
- Fix frequency scaling and ASLR where it matters; at minimum record them.

Distributed systems:

- Record node count, topology (regions, zones, RTT), instance type, and network
  (same rack vs cross-region). A 3-node LAN result does not transfer to WAN.
- Inject the faults you claim to tolerate: node kill, partition, slow disk,
  packet loss. State the fault model and the detection time.
- Measure **tail latency under load**, not at idle. Use an open-loop generator
  at a fixed rate (wrk2, vegeta, HdrHistogram) and read p99/p999.
- Coordinated omission inflates every percentile: a closed-loop client that
  stops sending while the server stalls hides the stall. Use open-loop
  arrival times and report the intended rate.
- Run long enough to reach steady state: compaction, GC, rebalancing and
  leader election all have timescales longer than 10 seconds.

## 4. Statistics

- At least 5-10 independent repetitions; 30+ when variance is high. One run is
  anecdote; best-of-N is a lie.
- Report median and p95 (and p99 for tail claims), plus a confidence interval.
  Bootstrap the CI (10k resamples) for latency; it assumes nothing about the
  distribution.
- Compare distributions, not just medians: Mann-Whitney U for non-normal
  latency, Welch's t-test only after checking normality and variance.
- Report an effect size (Cliff's delta, Cohen's d) and the absolute difference,
  not only a p-value. With enough samples, a 1% difference is "significant".
- Interleave A/B runs (A,B,A,B,...) so drift hits both. Do not run all A then
  all B.
- State N, the aggregation, and the CI method in the caption. "p99 = 12 ms" is
  not a result; "p99 = 12.4 ms (median of 10 runs, 95% CI 11.9-13.0)" is.

## 5. Reproducibility

Record with every result:

- commit SHA and dirty flag
- kernel, CPU model, core count, RAM, disk, NIC
- toolchain (`rustc -vV`, `gcc --version`), flags, `flake.lock` hash
- full config (workload, dataset, seeds, node count)
- the exact command, including prefix

```bash
# Both variants in the same shell => same compiler, flags, and libc.
nix develop -c cargo bench --bench kv -- --save-baseline main
nix develop -c cargo bench --bench kv --features leases -- --baseline main
```

```bash
hyperfine --warmup 3 --runs 20 \
  'target/release/server --config a.toml' \
  'target/release/server --config b.toml'
```

Raw results live in `bench/Results/<date>.json`, git-tracked. Never edit by
hand; the harness writes it.

```json
{
  "schema": 1,
  "date": "2026-12-02",
  "commit": "abc1234",
  "dirty": false,
  "kernel": "6.12.1",
  "cpu": "AMD EPYC 9354, 32 cores, SMT off",
  "toolchain": "rustc 1.90.0",
  "flake_lock": "sha256-...",
  "config": { "nodes": 3, "regions": 1, "reps": 10, "load_ops_s": 50000 },
  "command": "nix develop -c cargo bench --bench kv -- --save-baseline main",
  "results": [
    { "system": "raft-leases", "metric": "p99_commit_ms", "n": 10,
      "median": 12.4, "p95": 15.1, "ci95": [11.9, 13.0] },
    { "system": "strawman-single", "metric": "p99_commit_ms", "n": 10,
      "median": 3.1, "p95": 3.4, "ci95": [3.0, 3.2] }
  ]
}
```

- Criterion: `cargo bench -- --save-baseline <name>` stores runs under
  `target/criterion`; export the summary to the JSON above rather than
  committing the whole directory.
- One script regenerates every table and figure from `bench/Results/`:
  `scripts/bench-report`. If a number in the paper is not produced by that
  script, it is not trustworthy.

## 6. Paper Artifacts

- Tables and figures are generated from the JSON, never typed.
- Every caption names the artifact, the commit or date, N, and the aggregation:
  "p99 commit latency, 10 runs, median and 95% bootstrap CI; `bench/Results/
  2026-12-02.json`, commit abc1234."
- The appendix lists the exact commands, one per experiment, runnable from a
  clean checkout.
- Archive the artifact (Zenodo/DOI or a tagged repo) and say which commit the
  numbers correspond to.
- Report the negative and the boring results: ablations that did nothing, and
  the configuration where the system loses.

## 7. Anti-Patterns

- Best-of-N, or a single run presented as a distribution.
- Comparing at different load points, different hardware, or different flags.
- A tuned system against a default-configured baseline.
- Cherry-picking the workload or percentile that favors the system.
- Unaccounted harness overhead (serialization, tracing, logging) in the
  measured path.
- Noisy neighbors and thermal throttling left in the numbers.
- Proxy metrics that are cheaper to measure but do not imply the claim
  (throughput for latency, CPU time for wall time).
- Coordinated omission in a tail-latency claim.
- A figure that cannot be regenerated from committed raw data.

## Checklist

- [ ] Metric defined with unit, percentile, load point.
- [ ] Hypothesis and strawman written before the run.
- [ ] Same hardware, toolchain, flags, inputs, optimization level.
- [ ] `black_box` on inputs and outputs; no eliminated work.
- [ ] Warmup excluded; cold and hot reported where relevant.
- [ ] Governor, pinning, isolation and seeds recorded.
- [ ] Distributed: topology, faults, open-loop load, tail percentiles.
- [ ] >= 5-10 interleaved repetitions; median, p95, CI, effect size.
- [ ] JSON in `bench/Results/<date>.json`, commit and environment included.
- [ ] One script regenerates tables and figures.
- [ ] Captions and appendix commands tie every number to its artifact.
