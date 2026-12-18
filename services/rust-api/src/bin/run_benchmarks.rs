use simulation::{run_simulation, SimulationRequest};
use std::fs;
use std::path::Path;
use uuid::Uuid;

fn main() -> anyhow::Result<()> {
    let scenarios = vec![
        SimulationRequest {
            scenario_name: "small_20x15_20tasks".to_string(),
            seed: 1001,
            grid_cols: 20,
            grid_rows: 15,
            obstacle_density: 0.15,
            num_products: 20,
            num_tasks: 20,
            num_workers: 3,
            include_traces: false,
        },
        SimulationRequest {
            scenario_name: "medium_40x30_100tasks".to_string(),
            seed: 2026,
            grid_cols: 40,
            grid_rows: 30,
            obstacle_density: 0.20,
            num_products: 60,
            num_tasks: 100,
            num_workers: 6,
            include_traces: false,
        },
        SimulationRequest {
            scenario_name: "large_60x40_250tasks".to_string(),
            seed: 3099,
            grid_cols: 60,
            grid_rows: 40,
            obstacle_density: 0.22,
            num_products: 120,
            num_tasks: 250,
            num_workers: 10,
            include_traces: false,
        },
    ];

    let wh_id = Uuid::nil();
    let mut results = Vec::new();
    for s in scenarios {
        let res = run_simulation(wh_id, &s)?;
        println!(
            "Scenario {}: completed={}/{}, placement_improvement={}%",
            res.scenario_name, res.completed_tasks, s.num_tasks, res.placement_comparison.improvement_pct
        );
        for rc in &res.route_comparisons {
            println!(
                "  {:?}: dist={:.2}m, explored={}, time={:.3}ms",
                rc.algorithm, rc.total_distance_m, rc.total_explored_nodes, rc.execution_duration_ms
            );
        }
        results.push(res);
    }

    let out_dir = Path::new("benchmarks/results");
    fs::create_dir_all(out_dir)?;
    fs::write(
        out_dir.join("latest_benchmark.json"),
        serde_json::to_string_pretty(&results)?,
    )?;
    println!("Saved reproducible benchmark output to benchmarks/results/latest_benchmark.json");
    Ok(())
}
