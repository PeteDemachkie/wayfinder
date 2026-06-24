use std::collections::HashSet;

use image::GrayImage;

use crate::geometry::{NormalizedPoint, PixelPoint};
use crate::rng::XorShift64;

/// How stipple coordinates should be selected from the source image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StippleMethod {
    /// Legacy weighted random sampling.
    Random,
    /// Legacy grid sampling.
    Grid,
    /// Bridson-style disk sampling with luminance-dependent radius.
    WeightedPoisson,
    /// Weighted random initialization followed by approximate Lloyd relaxation.
    VoronoiRelaxed,
    /// Floyd-Steinberg dithering, extracting black pixels as points.
    FloydSteinberg,
    /// Weighted sampling that combines darkness with Sobel edge magnitude.
    EdgeWeighted,
}

/// Backwards-compatible name used by the original CLI/API.
pub type SamplingMode = StippleMethod;

/// Settings that control stipple generation.
#[derive(Debug, Clone, Copy)]
pub struct StippleOptions {
    /// Target number of coordinates to generate where the method supports it.
    pub points: usize,
    /// Seed for deterministic randomness.
    pub seed: u64,
    /// Stippling algorithm.
    pub mode: StippleMethod,
    /// Relaxation iterations for `VoronoiRelaxed`.
    pub lloyd_iterations: usize,
    /// Brightness threshold for `FloydSteinberg`.
    pub dither_threshold: f32,
    /// Downsampling factor for `FloydSteinberg`.
    pub dither_scale: u32,
    /// Attempts per active point for weighted Poisson disk sampling.
    pub poisson_attempts: usize,
    /// Blend of Sobel edge weight into luminance weight for `EdgeWeighted`.
    pub edge_bias: f32,
}

impl Default for StippleOptions {
    fn default() -> Self {
        Self {
            points: 25_000,
            seed: 0x572f_1ade_5eed,
            mode: StippleMethod::Random,
            lloyd_iterations: 4,
            dither_threshold: 127.5,
            dither_scale: 1,
            poisson_attempts: 24,
            edge_bias: 0.65,
        }
    }
}

/// Errors that can occur while converting an image into stipple points.
#[derive(Debug)]
pub enum StippleError {
    EmptyImage,
    NoDarkPixels,
}

impl std::fmt::Display for StippleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyImage => write!(f, "image has no pixels"),
            Self::NoDarkPixels => write!(f, "image has no dark pixels to stipple"),
        }
    }
}

impl std::error::Error for StippleError {}

pub fn stipple_from_luma(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    match options.mode {
        StippleMethod::Random => stipple_random(image, options),
        StippleMethod::Grid => stipple_grid(image, options),
        StippleMethod::WeightedPoisson => stipple_weighted_poisson(image, options),
        StippleMethod::VoronoiRelaxed => stipple_voronoi_relaxed(image, options),
        StippleMethod::FloydSteinberg => stipple_floyd_steinberg(image, options),
        StippleMethod::EdgeWeighted => stipple_edge_weighted(image, options),
    }
}

fn stipple_random(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let weights = WeightedImage::from_luma(image)?;
    let mut rng = XorShift64::new(options.seed);
    let mut points = Vec::with_capacity(options.points);

    for _ in 0..options.points {
        let pixel = weights.sample_pixel(&mut rng);
        let x = (pixel.x as f32 + rng.unit_f32()) / weights.width as f32;
        let y = (pixel.y as f32 + rng.unit_f32()) / weights.height as f32;
        points.push(NormalizedPoint { x, y });
    }

    Ok(points)
}

fn stipple_grid(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let weights = WeightedImage::from_luma(image)?;
    let aspect = weights.width as f32 / weights.height as f32;
    let mut columns = ((options.points as f32 * aspect).sqrt().ceil() as u32).max(1);
    let mut rows = ((options.points as f32 / columns as f32).ceil() as u32).max(1);
    let mut candidates;

    loop {
        candidates = grid_candidates(&weights, columns, rows);

        if candidates.len() >= options.points
            || (columns >= weights.width && rows >= weights.height)
        {
            break;
        }

        columns = (columns * 2).min(weights.width);
        rows = (rows * 2).min(weights.height);
    }

    if candidates.is_empty() {
        return Err(StippleError::NoDarkPixels);
    }

    candidates.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.row.cmp(&b.row))
            .then_with(|| a.column.cmp(&b.column))
    });

    Ok(candidates
        .into_iter()
        .take(options.points)
        .map(|candidate| {
            normalize_pixel_position(candidate.x, candidate.y, weights.width, weights.height)
        })
        .collect())
}

fn stipple_weighted_poisson(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let weights = WeightedImage::from_luma(image)?;
    let mut rng = XorShift64::new(options.seed);
    let area = (weights.width as f32) * (weights.height as f32);
    let base_radius = (area / options.points.max(1) as f32).sqrt().max(1.0);
    let min_radius = (base_radius * 0.45).max(1.0);
    let max_radius = (base_radius * 3.0).max(min_radius + 0.1);
    let cell_size = min_radius / 2.0_f32.sqrt();
    let grid_width = ((weights.width as f32) / cell_size).ceil() as usize;
    let grid_height = ((weights.height as f32) / cell_size).ceil() as usize;
    let mut grid = vec![None; grid_width * grid_height];
    let mut points = Vec::with_capacity(options.points);
    let mut active = Vec::new();

    let first = weights.sample_pixel(&mut rng);
    let first = FloatPoint {
        x: first.x as f32 + rng.unit_f32(),
        y: first.y as f32 + rng.unit_f32(),
    };
    insert_poisson_point(
        first,
        &mut points,
        &mut active,
        &mut grid,
        grid_width,
        cell_size,
    );

    while !active.is_empty() && points.len() < options.points {
        let active_pos = rng.range(active.len() as u64) as usize;
        let source = points[active[active_pos]];
        let source_radius = poisson_radius(&weights, source, min_radius, max_radius);
        let mut accepted = false;

        for _ in 0..options.poisson_attempts.max(1) {
            let angle = rng.unit_f32() * std::f32::consts::TAU;
            let distance = source_radius * (1.0 + rng.unit_f32());
            let candidate = FloatPoint {
                x: source.x + angle.cos() * distance,
                y: source.y + angle.sin() * distance,
            };

            if !candidate.in_bounds(weights.width, weights.height) {
                continue;
            }

            let darkness = weights.weight_at_float(candidate);
            if darkness <= 0.0 || rng.unit_f32() > darkness.max(0.05) {
                continue;
            }

            let radius = poisson_radius(&weights, candidate, min_radius, max_radius);
            if poisson_clear(
                candidate,
                radius,
                &points,
                &grid,
                grid_width,
                grid_height,
                cell_size,
            ) {
                insert_poisson_point(
                    candidate,
                    &mut points,
                    &mut active,
                    &mut grid,
                    grid_width,
                    cell_size,
                );
                accepted = true;
                break;
            }
        }

        if !accepted {
            active.swap_remove(active_pos);
        }
    }

    Ok(points
        .into_iter()
        .map(|point| normalize_pixel_position(point.x, point.y, weights.width, weights.height))
        .collect())
}

fn stipple_voronoi_relaxed(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let weights = WeightedImage::from_luma(image)?;
    let mut points = stipple_random(image, options)?
        .into_iter()
        .map(|point| FloatPoint {
            x: point.x * weights.width as f32,
            y: point.y * weights.height as f32,
        })
        .collect::<Vec<_>>();

    let cell_size = ((weights.width as f32 * weights.height as f32) / options.points.max(1) as f32)
        .sqrt()
        .max(2.0);

    for _ in 0..options.lloyd_iterations {
        let bins = PointBins::new(&points, weights.width, weights.height, cell_size);
        let mut accum = vec![CentroidAccum::default(); points.len()];
        let stride = relaxation_stride(weights.width, weights.height, options.points);

        for y in (0..weights.height).step_by(stride) {
            for x in (0..weights.width).step_by(stride) {
                let weight = weights.weight_at_pixel(x, y);
                if weight <= 0.0 {
                    continue;
                }

                if let Some(index) = bins.nearest(FloatPoint {
                    x: x as f32 + 0.5,
                    y: y as f32 + 0.5,
                }) {
                    accum[index].x += (x as f32 + 0.5) * weight;
                    accum[index].y += (y as f32 + 0.5) * weight;
                    accum[index].weight += weight;
                }
            }
        }

        for (point, accum) in points.iter_mut().zip(accum) {
            if accum.weight > 0.0 {
                point.x = (accum.x / accum.weight).clamp(0.0, weights.width as f32 - 0.001);
                point.y = (accum.y / accum.weight).clamp(0.0, weights.height as f32 - 0.001);
            }
        }
    }

    Ok(points
        .into_iter()
        .map(|point| normalize_pixel_position(point.x, point.y, weights.width, weights.height))
        .collect())
}

fn stipple_floyd_steinberg(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err(StippleError::EmptyImage);
    }

    let scale = options.dither_scale.max(1);
    let scaled_width = width.div_ceil(scale);
    let scaled_height = height.div_ceil(scale);
    let mut values = vec![0.0; (scaled_width * scaled_height) as usize];

    for y in 0..scaled_height {
        for x in 0..scaled_width {
            let mut sum = 0_u32;
            let mut count = 0_u32;
            for sy in 0..scale {
                for sx in 0..scale {
                    let px = x * scale + sx;
                    let py = y * scale + sy;
                    if px < width && py < height {
                        sum += image.get_pixel(px, py)[0] as u32;
                        count += 1;
                    }
                }
            }
            values[(y * scaled_width + x) as usize] = sum as f32 / count as f32;
        }
    }

    let mut points = Vec::new();
    for y in 0..scaled_height {
        for x in 0..scaled_width {
            let index = (y * scaled_width + x) as usize;
            let old = values[index];
            let new = if old < options.dither_threshold {
                0.0
            } else {
                255.0
            };
            let error = old - new;
            values[index] = new;

            if new == 0.0 {
                let px = ((x * scale) as f32 + scale as f32 * 0.5).min(width as f32 - 0.001);
                let py = ((y * scale) as f32 + scale as f32 * 0.5).min(height as f32 - 0.001);
                points.push(normalize_pixel_position(px, py, width, height));
            }

            diffuse_error(
                &mut values,
                scaled_width,
                scaled_height,
                x + 1,
                y,
                error,
                7.0 / 16.0,
            );
            if x > 0 {
                diffuse_error(
                    &mut values,
                    scaled_width,
                    scaled_height,
                    x - 1,
                    y + 1,
                    error,
                    3.0 / 16.0,
                );
            }
            diffuse_error(
                &mut values,
                scaled_width,
                scaled_height,
                x,
                y + 1,
                error,
                5.0 / 16.0,
            );
            diffuse_error(
                &mut values,
                scaled_width,
                scaled_height,
                x + 1,
                y + 1,
                error,
                1.0 / 16.0,
            );
        }
    }

    if points.is_empty() {
        return Err(StippleError::NoDarkPixels);
    }

    if points.len() > options.points {
        points = take_evenly(points, options.points);
    }

    Ok(points)
}

fn stipple_edge_weighted(
    image: &GrayImage,
    options: StippleOptions,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let weights = WeightedImage::from_luma(image)?;
    let edge_weights = sobel_edge_weights(image);
    let max_edge = edge_weights
        .iter()
        .copied()
        .fold(0.0_f32, f32::max)
        .max(1.0);
    let edge_bias = options.edge_bias.clamp(0.0, 1.0);
    let blended = weights
        .weights
        .iter()
        .zip(edge_weights)
        .map(|(darkness, edge)| {
            let edge = edge / max_edge;
            darkness * (1.0 - edge_bias) + edge * edge_bias
        })
        .collect::<Vec<_>>();
    let weighted = WeightedImage::from_weights(weights.width, weights.height, blended)?;

    sample_weighted_unique(&weighted, options.points, options.seed)
}

fn sample_weighted_unique(
    weights: &WeightedImage,
    points: usize,
    seed: u64,
) -> Result<Vec<NormalizedPoint>, StippleError> {
    let mut rng = XorShift64::new(seed);
    let mut seen = HashSet::with_capacity(points);
    let mut output = Vec::with_capacity(points);
    let max_attempts = points.saturating_mul(20).max(100);

    for _ in 0..max_attempts {
        if output.len() >= points {
            break;
        }
        let pixel = weights.sample_pixel(&mut rng);
        if seen.insert(pixel) {
            output.push(pixel.to_normalized(weights.width, weights.height));
        }
    }

    if output.is_empty() {
        Err(StippleError::NoDarkPixels)
    } else {
        Ok(output)
    }
}

#[derive(Debug)]
struct WeightedImage {
    width: u32,
    height: u32,
    weights: Vec<f32>,
    cumulative: Vec<f32>,
    total: f32,
}

impl WeightedImage {
    fn from_luma(image: &GrayImage) -> Result<Self, StippleError> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(StippleError::EmptyImage);
        }

        let weights = image
            .pixels()
            .map(|pixel| (255.0 - pixel[0] as f32) / 255.0)
            .collect::<Vec<_>>();
        Self::from_weights(width, height, weights)
    }

    fn from_weights(width: u32, height: u32, weights: Vec<f32>) -> Result<Self, StippleError> {
        let mut cumulative = Vec::with_capacity(weights.len());
        let mut total = 0.0;

        for &weight in &weights {
            total += weight.max(0.0);
            cumulative.push(total);
        }

        if total <= 0.0 {
            return Err(StippleError::NoDarkPixels);
        }

        Ok(Self {
            width,
            height,
            weights,
            cumulative,
            total,
        })
    }

    fn sample_pixel(&self, rng: &mut XorShift64) -> PixelPoint {
        let target = rng.unit_f32() * self.total;
        let index = self.cumulative.partition_point(|&sum| sum < target);
        let index = index.min(self.cumulative.len() - 1) as u32;
        PixelPoint {
            x: index % self.width,
            y: index / self.width,
        }
    }

    fn weight_at_pixel(&self, x: u32, y: u32) -> f32 {
        self.weights[(y * self.width + x) as usize]
    }

    fn weight_at_float(&self, point: FloatPoint) -> f32 {
        let x = point.x.floor().clamp(0.0, self.width as f32 - 1.0) as u32;
        let y = point.y.floor().clamp(0.0, self.height as f32 - 1.0) as u32;
        self.weight_at_pixel(x, y)
    }
}

#[derive(Debug, Clone, Copy)]
struct FloatPoint {
    x: f32,
    y: f32,
}

impl FloatPoint {
    fn in_bounds(self, width: u32, height: u32) -> bool {
        self.x >= 0.0 && self.y >= 0.0 && self.x < width as f32 && self.y < height as f32
    }

    fn distance_squared(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }
}

#[derive(Debug)]
struct GridCandidate {
    weight: f32,
    row: u32,
    column: u32,
    x: f32,
    y: f32,
}

#[derive(Debug, Default, Clone, Copy)]
struct CentroidAccum {
    x: f32,
    y: f32,
    weight: f32,
}

struct PointBins {
    bins: Vec<Vec<usize>>,
    columns: usize,
    rows: usize,
    cell_size: f32,
    points: Vec<FloatPoint>,
}

impl PointBins {
    fn new(points: &[FloatPoint], width: u32, height: u32, cell_size: f32) -> Self {
        let columns = ((width as f32) / cell_size).ceil().max(1.0) as usize;
        let rows = ((height as f32) / cell_size).ceil().max(1.0) as usize;
        let mut bins = vec![Vec::new(); columns * rows];

        for (index, &point) in points.iter().enumerate() {
            let cell = bin_index(point, columns, rows, cell_size);
            bins[cell].push(index);
        }

        Self {
            bins,
            columns,
            rows,
            cell_size,
            points: points.to_vec(),
        }
    }

    fn nearest(&self, point: FloatPoint) -> Option<usize> {
        let column = (point.x / self.cell_size)
            .floor()
            .clamp(0.0, (self.columns - 1) as f32) as i32;
        let row = (point.y / self.cell_size)
            .floor()
            .clamp(0.0, (self.rows - 1) as f32) as i32;
        let mut best = None;

        for radius in 0..=2_i32 {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs() != radius && dy.abs() != radius {
                        continue;
                    }
                    let x = column + dx;
                    let y = row + dy;
                    if x < 0 || y < 0 || x >= self.columns as i32 || y >= self.rows as i32 {
                        continue;
                    }
                    for &index in &self.bins[y as usize * self.columns + x as usize] {
                        let distance = point.distance_squared(self.points[index]);
                        let replace = best
                            .map(|(best_distance, best_index)| {
                                distance < best_distance
                                    || (distance == best_distance && index < best_index)
                            })
                            .unwrap_or(true);
                        if replace {
                            best = Some((distance, index));
                        }
                    }
                }
            }
            if best.is_some() {
                return best.map(|(_, index)| index);
            }
        }

        best.map(|(_, index)| index)
    }
}

fn grid_candidates(weights: &WeightedImage, columns: u32, rows: u32) -> Vec<GridCandidate> {
    let mut candidates = Vec::with_capacity((columns as usize) * (rows as usize));

    for row in 0..rows {
        for column in 0..columns {
            let x = ((column as f32 + 0.5) * weights.width as f32 / columns as f32)
                .min(weights.width as f32 - 0.001);
            let y = ((row as f32 + 0.5) * weights.height as f32 / rows as f32)
                .min(weights.height as f32 - 0.001);
            let weight = weights.weight_at_float(FloatPoint { x, y });

            if weight > 0.0 {
                candidates.push(GridCandidate {
                    weight,
                    row,
                    column,
                    x,
                    y,
                });
            }
        }
    }

    candidates
}

fn poisson_radius(
    weights: &WeightedImage,
    point: FloatPoint,
    min_radius: f32,
    max_radius: f32,
) -> f32 {
    let darkness = weights.weight_at_float(point).clamp(0.0, 1.0);
    max_radius - (max_radius - min_radius) * darkness
}

fn poisson_clear(
    candidate: FloatPoint,
    radius: f32,
    points: &[FloatPoint],
    grid: &[Option<usize>],
    grid_width: usize,
    grid_height: usize,
    cell_size: f32,
) -> bool {
    let cell_x = (candidate.x / cell_size).floor() as i32;
    let cell_y = (candidate.y / cell_size).floor() as i32;
    let search = (radius / cell_size).ceil() as i32 + 1;
    let min_distance = radius * radius;

    for y in (cell_y - search).max(0)..=(cell_y + search).min(grid_height as i32 - 1) {
        for x in (cell_x - search).max(0)..=(cell_x + search).min(grid_width as i32 - 1) {
            if let Some(index) = grid[y as usize * grid_width + x as usize] {
                if candidate.distance_squared(points[index]) < min_distance {
                    return false;
                }
            }
        }
    }

    true
}

fn insert_poisson_point(
    point: FloatPoint,
    points: &mut Vec<FloatPoint>,
    active: &mut Vec<usize>,
    grid: &mut [Option<usize>],
    grid_width: usize,
    cell_size: f32,
) {
    let index = points.len();
    let cell_x = (point.x / cell_size).floor() as usize;
    let cell_y = (point.y / cell_size).floor() as usize;

    points.push(point);
    active.push(index);
    grid[cell_y * grid_width + cell_x] = Some(index);
}

fn diffuse_error(
    values: &mut [f32],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    error: f32,
    factor: f32,
) {
    if x < width && y < height {
        values[(y * width + x) as usize] += error * factor;
    }
}

fn sobel_edge_weights(image: &GrayImage) -> Vec<f32> {
    let (width, height) = image.dimensions();
    let mut edges = vec![0.0; (width * height) as usize];

    if width < 3 || height < 3 {
        return edges;
    }

    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let p = |dx: i32, dy: i32| -> f32 {
                image.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)[0] as f32
            };

            let gx = -p(-1, -1) + p(1, -1) - 2.0 * p(-1, 0) + 2.0 * p(1, 0) - p(-1, 1) + p(1, 1);
            let gy = -p(-1, -1) - 2.0 * p(0, -1) - p(1, -1) + p(-1, 1) + 2.0 * p(0, 1) + p(1, 1);

            edges[(y * width + x) as usize] = (gx * gx + gy * gy).sqrt();
        }
    }

    edges
}

fn relaxation_stride(width: u32, height: u32, points: usize) -> usize {
    let pixels = width as usize * height as usize;
    let target_samples = points.saturating_mul(24).max(1);

    if pixels <= target_samples {
        1
    } else {
        ((pixels as f32 / target_samples as f32).sqrt().floor() as usize).max(1)
    }
}

fn bin_index(point: FloatPoint, columns: usize, rows: usize, cell_size: f32) -> usize {
    let column = (point.x / cell_size)
        .floor()
        .clamp(0.0, (columns - 1) as f32) as usize;
    let row = (point.y / cell_size).floor().clamp(0.0, (rows - 1) as f32) as usize;
    row * columns + column
}

fn normalize_pixel_position(x: f32, y: f32, width: u32, height: u32) -> NormalizedPoint {
    NormalizedPoint {
        x: (x / width as f32).clamp(0.0, 1.0),
        y: (y / height as f32).clamp(0.0, 1.0),
    }
}

fn take_evenly(points: Vec<NormalizedPoint>, target: usize) -> Vec<NormalizedPoint> {
    if target == 0 || points.len() <= target {
        return points;
    }

    let step = points.len() as f32 / target as f32;
    (0..target)
        .map(|i| points[(i as f32 * step).floor() as usize])
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use image::Luma;

    use super::*;

    #[test]
    fn random_is_deterministic_for_same_seed() {
        let image = GrayImage::from_pixel(8, 8, Luma([0]));
        let options = StippleOptions {
            points: 32,
            seed: 12,
            ..StippleOptions::default()
        };

        assert_eq!(
            stipple_from_luma(&image, options).unwrap(),
            stipple_from_luma(&image, options).unwrap()
        );
    }

    #[test]
    fn new_methods_are_deterministic_for_same_seed() {
        let mut image = GrayImage::from_pixel(16, 16, Luma([255]));
        for y in 4..12 {
            for x in 4..12 {
                image.put_pixel(x, y, Luma([0]));
            }
        }

        for mode in [
            StippleMethod::WeightedPoisson,
            StippleMethod::VoronoiRelaxed,
            StippleMethod::FloydSteinberg,
            StippleMethod::EdgeWeighted,
        ] {
            let options = StippleOptions {
                points: 24,
                seed: 99,
                mode,
                lloyd_iterations: 1,
                ..StippleOptions::default()
            };

            assert_eq!(
                stipple_from_luma(&image, options).unwrap(),
                stipple_from_luma(&image, options).unwrap(),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn darker_pixels_receive_points() {
        let mut image = GrayImage::from_pixel(2, 1, Luma([255]));
        image.put_pixel(1, 0, Luma([0]));

        let points = stipple_from_luma(
            &image,
            StippleOptions {
                points: 50,
                ..StippleOptions::default()
            },
        )
        .unwrap();

        assert_eq!(points.len(), 50);
        assert!(points.iter().all(|point| point.x >= 0.5));
    }

    #[test]
    fn normalized_points_stay_within_unit_bounds_for_all_methods() {
        let image = GrayImage::from_pixel(12, 10, Luma([0]));

        for mode in [
            StippleMethod::Random,
            StippleMethod::Grid,
            StippleMethod::WeightedPoisson,
            StippleMethod::VoronoiRelaxed,
            StippleMethod::FloydSteinberg,
            StippleMethod::EdgeWeighted,
        ] {
            let points = stipple_from_luma(
                &image,
                StippleOptions {
                    points: 20,
                    mode,
                    lloyd_iterations: 1,
                    ..StippleOptions::default()
                },
            )
            .unwrap();

            assert!(!points.is_empty(), "{mode:?}");
            assert!(
                points.iter().all(|point| {
                    (0.0..=1.0).contains(&point.x) && (0.0..=1.0).contains(&point.y)
                }),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn grid_mode_places_points_on_cell_centers() {
        let image = GrayImage::from_pixel(4, 4, Luma([0]));

        let points = stipple_from_luma(
            &image,
            StippleOptions {
                points: 4,
                mode: StippleMethod::Grid,
                ..StippleOptions::default()
            },
        )
        .unwrap();

        assert_eq!(points.len(), 4);
        assert_eq!(points[0], NormalizedPoint { x: 0.25, y: 0.25 });
        assert_eq!(points[1], NormalizedPoint { x: 0.75, y: 0.25 });
    }

    #[test]
    fn poisson_has_no_duplicate_pixels() {
        let image = GrayImage::from_pixel(32, 32, Luma([0]));
        let points = stipple_from_luma(
            &image,
            StippleOptions {
                points: 80,
                mode: StippleMethod::WeightedPoisson,
                seed: 4,
                ..StippleOptions::default()
            },
        )
        .unwrap();
        let pixels = points
            .iter()
            .map(|point| point.to_pixel(32, 32))
            .collect::<HashSet<_>>();

        assert_eq!(pixels.len(), points.len());
    }

    #[test]
    fn floyd_and_edge_methods_have_no_duplicate_pixels() {
        let image = GrayImage::from_pixel(24, 24, Luma([0]));

        for mode in [StippleMethod::FloydSteinberg, StippleMethod::EdgeWeighted] {
            let points = stipple_from_luma(
                &image,
                StippleOptions {
                    points: 80,
                    mode,
                    ..StippleOptions::default()
                },
            )
            .unwrap();
            let pixels = points
                .iter()
                .map(|point| point.to_pixel(24, 24))
                .collect::<HashSet<_>>();

            assert_eq!(pixels.len(), points.len(), "{mode:?}");
        }
    }

    #[test]
    fn floyd_steinberg_extracts_black_pixels() {
        let image = GrayImage::from_pixel(8, 8, Luma([0]));
        let points = stipple_from_luma(
            &image,
            StippleOptions {
                points: 64,
                mode: StippleMethod::FloydSteinberg,
                ..StippleOptions::default()
            },
        )
        .unwrap();

        assert!(!points.is_empty());
    }
}
