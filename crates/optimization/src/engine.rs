use crate::model::{
    OptimizationMetrics, OptimizationStrategy, PlacementItemInput, PlacementOptimizationRequest,
    PlacementOptimizationResponse, PlacementRecommendation,
};
use rand::prelude::*;
use rand_chacha::ChaCha8Rng;
use shared::{ApiError, Point3D};
use spatial::StorageLocation;
use std::collections::HashMap;
use std::time::Instant;
use uuid::Uuid;

/// Evaluates an assignment (`item_idx -> location_idx`) against capacity, weight, dimension, and restriction constraints.
fn evaluate_assignment(
    assignment: &[usize],
    items: &[PlacementItemInput],
    locations: &[StorageLocation],
    dispatch_point: Point3D,
    req: &PlacementOptimizationRequest,
) -> (f64, OptimizationMetrics) {
    let mut loc_used_units = vec![0i32; locations.len()];
    let mut loc_used_weight = vec![0.0f64; locations.len()];
    let mut violations = 0usize;
    let mut retrieval_cost = 0.0f64;

    let max_dist = locations
        .iter()
        .map(|l| l.access_point.distance_2d(&dispatch_point))
        .fold(1.0f64, f64::max);

    for (i, &loc_idx) in assignment.iter().enumerate() {
        let item = &items[i];
        let loc = &locations[loc_idx];
        loc_used_units[loc_idx] += item.quantity.max(1);
        loc_used_weight[loc_idx] += item.weight_kg * (item.quantity.max(1) as f64);

        if item.requires_unrestricted && loc.is_restricted {
            violations += 1;
        }
        if item.dimensions.width_m > loc.dimensions.width_m
            || item.dimensions.depth_m > loc.dimensions.depth_m
            || item.dimensions.height_m > loc.dimensions.height_m
        {
            violations += 1;
        }

        let dist = loc.access_point.distance_2d(&dispatch_point);
        let urgency_factor = match item.days_until_expiry {
            Some(d) if d <= 7 => 2.5,
            Some(d) if d <= 30 => 1.5,
            _ => 1.0,
        };
        retrieval_cost += dist * (item.retrieval_frequency.max(0.1)) * urgency_factor;
    }

    let mut used_locations = 0usize;
    let mut total_capacity = 0i64;
    let mut total_assigned_units = 0i64;

    for (j, loc) in locations.iter().enumerate() {
        if loc_used_units[j] > loc.capacity_units {
            violations += 1;
        }
        if let Some(max_w) = loc.max_weight_kg {
            if loc_used_weight[j] > max_w {
                violations += 1;
            }
        }
        if loc_used_units[j] > 0 {
            used_locations += 1;
            total_capacity += loc.capacity_units as i64;
            total_assigned_units += loc_used_units[j] as i64;
        }
    }

    let utilization_pct = if total_capacity > 0 {
        ((total_assigned_units as f64) / (total_capacity as f64) * 100.0).min(100.0)
    } else {
        0.0
    };

    let norm_cost = retrieval_cost / (items.len().max(1) as f64 * max_dist * 2.5);
    let penalty = (violations as f64) * 5.0;
    let objective_score = (1.0 / (1.0 + norm_cost)) * req.weight_distance
        + (utilization_pct / 100.0) * req.weight_utilization
        + (1.0 / (1.0 + norm_cost * req.weight_expiry_urgency.max(0.1))) * req.weight_expiry_urgency
        - penalty;

    let _ = used_locations;
    let metrics = OptimizationMetrics {
        strategy: String::new(),
        estimated_retrieval_cost: (retrieval_cost * 100.0).round() / 100.0,
        storage_utilization_pct: (utilization_pct * 100.0).round() / 100.0,
        objective_score: (objective_score * 1000.0).round() / 1000.0,
        constraint_violations: violations,
    };
    (objective_score, metrics)
}

fn is_feasible(
    item: &PlacementItemInput,
    loc: &StorageLocation,
    used_units: i32,
    used_weight: f64,
) -> bool {
    if item.requires_unrestricted && loc.is_restricted {
        return false;
    }
    if item.dimensions.width_m > loc.dimensions.width_m
        || item.dimensions.depth_m > loc.dimensions.depth_m
        || item.dimensions.height_m > loc.dimensions.height_m
    {
        return false;
    }
    if used_units + item.quantity.max(1) > loc.capacity_units {
        return false;
    }
    if let Some(max_w) = loc.max_weight_kg {
        if used_weight + item.weight_kg * (item.quantity.max(1) as f64) > max_w {
            return false;
        }
    }
    true
}

/// Deterministic heuristic baseline: sorts items by priority (frequency * expiry urgency)
/// and greedily assigns each to the closest feasible storage location from dispatch.
fn heuristic_assignment(
    items: &[PlacementItemInput],
    locations: &[StorageLocation],
    dispatch_point: Point3D,
) -> Vec<usize> {
    let mut item_order: Vec<usize> = (0..items.len()).collect();
    item_order.sort_by(|&a, &b| {
        let score_a = items[a].retrieval_frequency
            * match items[a].days_until_expiry {
                Some(d) if d <= 7 => 2.5,
                Some(d) if d <= 30 => 1.5,
                _ => 1.0,
            };
        let score_b = items[b].retrieval_frequency
            * match items[b].days_until_expiry {
                Some(d) if d <= 7 => 2.5,
                Some(d) if d <= 30 => 1.5,
                _ => 1.0,
            };
        score_b
            .partial_cmp(&score_a)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut loc_order: Vec<usize> = (0..locations.len()).collect();
    loc_order.sort_by(|&a, &b| {
        locations[a]
            .access_point
            .distance_2d(&dispatch_point)
            .partial_cmp(&locations[b].access_point.distance_2d(&dispatch_point))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut assignment = vec![0usize; items.len()];
    let mut used_units = vec![0i32; locations.len()];
    let mut used_weight = vec![0.0f64; locations.len()];

    for item_idx in item_order {
        let item = &items[item_idx];
        let chosen = loc_order
            .iter()
            .copied()
            .find(|&loc_idx| {
                is_feasible(
                    item,
                    &locations[loc_idx],
                    used_units[loc_idx],
                    used_weight[loc_idx],
                )
            })
            .unwrap_or(loc_order[0]);
        assignment[item_idx] = chosen;
        used_units[chosen] += item.quantity.max(1);
        used_weight[chosen] += item.weight_kg * (item.quantity.max(1) as f64);
    }

    assignment
}

pub fn optimize_placement(
    warehouse_id: Uuid,
    items: &[PlacementItemInput],
    locations: &[StorageLocation],
    dispatch_point: Point3D,
    req: &PlacementOptimizationRequest,
) -> Result<PlacementOptimizationResponse, ApiError> {
    if items.len() > 500 {
        return Err(ApiError::PayloadTooLarge(
            "Optimization workload exceeds safety limit of 500 items".to_string(),
        ));
    }
    if locations.is_empty() {
        return Err(ApiError::Unprocessable(
            "Cannot optimize placement: warehouse layout has no storage locations".to_string(),
        ));
    }
    if items.is_empty() {
        return Err(ApiError::Unprocessable(
            "Cannot optimize placement: no products/batches available to allocate".to_string(),
        ));
    }

    let started = Instant::now();
    let baseline_assign = heuristic_assignment(items, locations, dispatch_point);
    let (baseline_score, mut baseline_metrics) =
        evaluate_assignment(&baseline_assign, items, locations, dispatch_point, req);
    baseline_metrics.strategy = "deterministic_heuristic".to_string();

    let (best_assign, optimized_metrics) = match req.strategy {
        OptimizationStrategy::Heuristic => {
            let mut m = baseline_metrics.clone();
            m.strategy = "heuristic".to_string();
            (baseline_assign, m)
        }
        OptimizationStrategy::GeneticAlgorithm => {
            let pop_size = req.population_size.clamp(10, 100);
            let generations = req.generations.clamp(5, 200);
            let mut rng = ChaCha8Rng::seed_from_u64(req.seed);

            let mut population: Vec<Vec<usize>> = Vec::with_capacity(pop_size);
            population.push(baseline_assign.clone());
            for _ in 1..pop_size {
                let mut chrom = baseline_assign.clone();
                for gene in &mut chrom {
                    if rng.random_bool(0.35) {
                        *gene = rng.random_range(0..locations.len());
                    }
                }
                population.push(chrom);
            }

            let mut best_chrom = baseline_assign.clone();
            let mut best_score = baseline_score;

            for _gen in 0..generations {
                let mut scored: Vec<(f64, Vec<usize>)> = population
                    .into_iter()
                    .map(|c| {
                        let (s, _) = evaluate_assignment(&c, items, locations, dispatch_point, req);
                        (s, c)
                    })
                    .collect();
                scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

                if scored[0].0 > best_score {
                    best_score = scored[0].0;
                    best_chrom = scored[0].1.clone();
                }

                // Elitism (top 20%) + tournament selection + uniform crossover + mutation
                let elite_count = (pop_size / 5).max(2);
                let mut next_pop: Vec<Vec<usize>> =
                    scored.iter().take(elite_count).map(|(_, c)| c.clone()).collect();

                while next_pop.len() < pop_size {
                    let p1 = &scored[rng.random_range(0..pop_size.min(scored.len()))].1;
                    let p2 = &scored[rng.random_range(0..pop_size.min(scored.len()))].1;
                    let mut child = Vec::with_capacity(items.len());
                    for i in 0..items.len() {
                        let mut g = if rng.random_bool(0.5) { p1[i] } else { p2[i] };
                        if rng.random_bool(0.08) {
                            g = rng.random_range(0..locations.len());
                        }
                        child.push(g);
                    }
                    next_pop.push(child);
                }
                population = next_pop;
            }

            let (_, mut metrics) =
                evaluate_assignment(&best_chrom, items, locations, dispatch_point, req);
            metrics.strategy = "genetic_algorithm".to_string();
            (best_chrom, metrics)
        }
    };

    let loc_by_id: HashMap<Uuid, &StorageLocation> =
        locations.iter().map(|l| (l.id, l)).collect();

    let recommendations: Vec<PlacementRecommendation> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let rec_loc = &locations[best_assign[i]];
            let new_dist = rec_loc.access_point.distance_2d(&dispatch_point);
            let old_dist = item
                .current_location_id
                .and_then(|id| loc_by_id.get(&id))
                .map(|l| l.access_point.distance_2d(&dispatch_point))
                .unwrap_or(new_dist);
            let saving = ((old_dist - new_dist) * 100.0).round() / 100.0;
            PlacementRecommendation {
                product_id: item.product_id,
                sku: item.sku.clone(),
                current_location_id: item.current_location_id,
                recommended_location_id: rec_loc.id,
                recommended_location_code: rec_loc.code.clone(),
                reason: format!(
                    "Assigned to {} (freq={:.1}, expiry_days={:?}, distance_to_dispatch={:.2}m)",
                    rec_loc.code, item.retrieval_frequency, item.days_until_expiry, new_dist
                ),
                estimated_distance_saving_m: saving,
            }
        })
        .collect();

    let improvement_pct = if baseline_metrics.estimated_retrieval_cost > 0.0 {
        ((baseline_metrics.estimated_retrieval_cost - optimized_metrics.estimated_retrieval_cost)
            / baseline_metrics.estimated_retrieval_cost
            * 100.0
            * 100.0)
            .round()
            / 100.0
    } else {
        0.0
    };

    Ok(PlacementOptimizationResponse {
        run_id: Uuid::now_v7(),
        warehouse_id,
        strategy: req.strategy,
        auto_applied: false,
        confirmation_required: true,
        baseline: baseline_metrics,
        optimized: optimized_metrics,
        improvement_pct,
        execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
        recommendations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::Dimensions3D;

    #[test]
    fn optimization_respects_constraints_and_never_auto_applies() {
        let dispatch = Point3D::new(0.0, 0.0, 0.0);
        let loc_near = StorageLocation {
            id: Uuid::new_v4(),
            code: "NEAR-1".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(2.0, 0.0, 2.0),
            dimensions: Dimensions3D {
                width_m: 2.0,
                height_m: 2.0,
                depth_m: 2.0,
            },
            access_point: Point3D::new(2.0, 0.0, 3.0),
            capacity_units: 100,
            occupied_units: 0,
            max_weight_kg: Some(500.0),
            is_restricted: false,
        };
        let loc_far = StorageLocation {
            id: Uuid::new_v4(),
            code: "FAR-1".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 2,
            position: Point3D::new(30.0, 0.0, 25.0),
            dimensions: Dimensions3D {
                width_m: 2.0,
                height_m: 2.0,
                depth_m: 2.0,
            },
            access_point: Point3D::new(30.0, 0.0, 24.0),
            capacity_units: 100,
            occupied_units: 0,
            max_weight_kg: Some(500.0),
            is_restricted: false,
        };

        let items = vec![
            PlacementItemInput {
                product_id: Uuid::new_v4(),
                sku: "FAST-EXP".into(),
                current_location_id: Some(loc_far.id),
                retrieval_frequency: 10.0,
                days_until_expiry: Some(4),
                quantity: 20,
                weight_kg: 1.0,
                dimensions: Dimensions3D {
                    width_m: 0.5,
                    height_m: 0.5,
                    depth_m: 0.5,
                },
                requires_unrestricted: true,
            },
            PlacementItemInput {
                product_id: Uuid::new_v4(),
                sku: "SLOW-ITEM".into(),
                current_location_id: Some(loc_near.id),
                retrieval_frequency: 0.5,
                days_until_expiry: Some(200),
                quantity: 10,
                weight_kg: 1.0,
                dimensions: Dimensions3D {
                    width_m: 0.5,
                    height_m: 0.5,
                    depth_m: 0.5,
                },
                requires_unrestricted: true,
            },
        ];

        let req = PlacementOptimizationRequest::default();
        let res = optimize_placement(
            Uuid::new_v4(),
            &items,
            &[loc_far.clone(), loc_near.clone()],
            dispatch,
            &req,
        )
        .unwrap();

        assert!(!res.auto_applied);
        assert!(res.confirmation_required);
        assert_eq!(res.optimized.constraint_violations, 0);
        // High-frequency urgent SKU should be placed at NEAR-1
        assert_eq!(res.recommendations[0].recommended_location_id, loc_near.id);
    }
}
