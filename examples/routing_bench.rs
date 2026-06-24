use std::time::Instant;

use wayfinder::{NearestNeighborOptimizer, NormalizedPoint, RouteOptimizer, TwoOptOptimizer};

fn main() {
    let points = synthetic_points(20_000);

    let start = Instant::now();
    let nearest = NearestNeighborOptimizer.optimize(&points);
    let nearest_elapsed = start.elapsed();

    let start = Instant::now();
    let two_opt = TwoOptOptimizer { max_passes: 2 }.optimize(&points);
    let two_opt_elapsed = start.elapsed();

    println!("points: {}", points.len());
    println!("nearest route len: {}", nearest.len());
    println!("two-opt route len: {}", two_opt.len());
    println!("nearest-neighbor: {:.2?}", nearest_elapsed);
    println!("nearest + 2-opt: {:.2?}", two_opt_elapsed);
}

fn synthetic_points(count: usize) -> Vec<NormalizedPoint> {
    let mut state = 0x572f_1ade_5eed_u64;
    let mut points = Vec::with_capacity(count);

    for _ in 0..count {
        state = next(state);
        let x = unit(state);
        state = next(state);
        let y = unit(state);
        points.push(NormalizedPoint { x, y });
    }

    points
}

fn next(mut value: u64) -> u64 {
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    value
}

fn unit(value: u64) -> f32 {
    const SCALE: f32 = 1.0 / ((1_u64 << 24) as f32);
    ((value >> 40) as f32) * SCALE
}
