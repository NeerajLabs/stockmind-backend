# Reproducible Algorithm Benchmarks

Run identical-condition benchmarks across BFS, Dijkstra, A*, Deterministic Heuristic Placement, and Genetic Algorithm Placement:

```bash
cargo run --release --bin run-benchmarks
```

Results are written to `benchmarks/results/latest_benchmark.json` with fixed RNG seeds (`1001`, `2026`, `3099`) and actual wall-clock measurements (`std::time::Instant`).
