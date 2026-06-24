use crate::geometry::NormalizedPoint;

/// Route optimizer implementations return an ordering of point indices.
pub trait RouteOptimizer {
    fn optimize(&self, points: &[NormalizedPoint]) -> Vec<usize>;
}

/// Route strategy selected by the CLI or callers that do not need a custom optimizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteMethod {
    None,
    NearestNeighbor,
    TwoOpt,
}

/// Settings for built-in route optimizers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteOptions {
    pub method: RouteMethod,
    pub two_opt_passes: usize,
}

impl Default for RouteOptions {
    fn default() -> Self {
        Self {
            method: RouteMethod::TwoOpt,
            two_opt_passes: 8,
        }
    }
}

/// Deterministic nearest-neighbor routing backed by a KD-tree.
#[derive(Debug, Default, Clone, Copy)]
pub struct NearestNeighborOptimizer;

impl RouteOptimizer for NearestNeighborOptimizer {
    fn optimize(&self, points: &[NormalizedPoint]) -> Vec<usize> {
        nearest_neighbor_route(points)
    }
}

/// Nearest-neighbor initialization followed by bounded 2-opt improvement.
#[derive(Debug, Clone, Copy)]
pub struct TwoOptOptimizer {
    pub max_passes: usize,
}

impl Default for TwoOptOptimizer {
    fn default() -> Self {
        Self { max_passes: 8 }
    }
}

impl RouteOptimizer for TwoOptOptimizer {
    fn optimize(&self, points: &[NormalizedPoint]) -> Vec<usize> {
        let mut route = nearest_neighbor_route(points);
        improve_route_with_two_opt(points, &mut route, self.max_passes);
        route
    }
}

pub(crate) fn optimize_route(points: &[NormalizedPoint], options: RouteOptions) -> Vec<usize> {
    match options.method {
        RouteMethod::None => (0..points.len()).collect(),
        RouteMethod::NearestNeighbor => NearestNeighborOptimizer.optimize(points),
        RouteMethod::TwoOpt => TwoOptOptimizer {
            max_passes: options.two_opt_passes,
        }
        .optimize(points),
    }
}

fn nearest_neighbor_route(points: &[NormalizedPoint]) -> Vec<usize> {
    if points.len() < 2 {
        return (0..points.len()).collect();
    }

    let tree = KdTree::new(points);
    let mut visited = vec![false; points.len()];
    let mut route = Vec::with_capacity(points.len());
    let mut current = 0;

    visited[current] = true;
    route.push(current);

    for _ in 1..points.len() {
        let next = tree
            .nearest_unvisited(points[current], &visited)
            .expect("an unvisited point exists");
        visited[next] = true;
        route.push(next);
        current = next;
    }

    route
}

fn improve_route_with_two_opt(points: &[NormalizedPoint], route: &mut [usize], max_passes: usize) {
    if route.len() < 4 || max_passes == 0 {
        return;
    }

    for _ in 0..max_passes {
        let mut improved = false;

        for i in 0..route.len() - 3 {
            for k in i + 2..route.len() - 1 {
                let a = points[route[i]];
                let b = points[route[i + 1]];
                let c = points[route[k]];
                let d = points[route[k + 1]];

                // 2-opt removes crossing or wasteful edges by reversing the middle segment.
                let current = a.distance_squared(b) + c.distance_squared(d);
                let proposed = a.distance_squared(c) + b.distance_squared(d);
                if proposed + f32::EPSILON < current {
                    route[i + 1..=k].reverse();
                    improved = true;
                }
            }
        }

        if !improved {
            break;
        }
    }
}

#[derive(Debug)]
struct KdTree {
    nodes: Vec<KdNode>,
    root: Option<usize>,
    points: Vec<NormalizedPoint>,
}

#[derive(Debug, Clone, Copy)]
struct KdNode {
    point_index: usize,
    axis: usize,
    left: Option<usize>,
    right: Option<usize>,
}

impl KdTree {
    fn new(points: &[NormalizedPoint]) -> Self {
        let mut tree = Self {
            nodes: Vec::with_capacity(points.len()),
            root: None,
            points: points.to_vec(),
        };
        let mut indices = (0..points.len()).collect::<Vec<_>>();
        tree.root = tree.build(&mut indices, 0);
        tree
    }

    fn build(&mut self, indices: &mut [usize], depth: usize) -> Option<usize> {
        if indices.is_empty() {
            return None;
        }

        let axis = depth % 2;
        indices.sort_unstable_by(|&a, &b| {
            coord(self.points[a], axis)
                .total_cmp(&coord(self.points[b], axis))
                .then_with(|| a.cmp(&b))
        });

        let mid = indices.len() / 2;
        let point_index = indices[mid];
        let node_index = self.nodes.len();
        self.nodes.push(KdNode {
            point_index,
            axis,
            left: None,
            right: None,
        });

        let (left, right_with_mid) = indices.split_at_mut(mid);
        let right = &mut right_with_mid[1..];
        let left_node = self.build(left, depth + 1);
        let right_node = self.build(right, depth + 1);

        self.nodes[node_index].left = left_node;
        self.nodes[node_index].right = right_node;
        Some(node_index)
    }

    fn nearest_unvisited(&self, query: NormalizedPoint, visited: &[bool]) -> Option<usize> {
        let mut best = None;
        self.search(self.root?, query, visited, &mut best);
        best.map(|(_, index)| index)
    }

    fn search(
        &self,
        node_index: usize,
        query: NormalizedPoint,
        visited: &[bool],
        best: &mut Option<(f32, usize)>,
    ) {
        let node = self.nodes[node_index];
        let point = self.points[node.point_index];

        if !visited[node.point_index] {
            let distance = query.distance_squared(point);
            let replace = best
                .map(|(best_distance, best_index)| {
                    distance < best_distance
                        || (distance == best_distance && node.point_index < best_index)
                })
                .unwrap_or(true);
            if replace {
                *best = Some((distance, node.point_index));
            }
        }

        let delta = coord(query, node.axis) - coord(point, node.axis);
        let (near, far) = if delta <= 0.0 {
            (node.left, node.right)
        } else {
            (node.right, node.left)
        };

        if let Some(near) = near {
            self.search(near, query, visited, best);
        }

        let best_distance = best.map(|(distance, _)| distance).unwrap_or(f32::INFINITY);
        if delta * delta <= best_distance {
            if let Some(far) = far {
                self.search(far, query, visited, best);
            }
        }
    }
}

fn coord(point: NormalizedPoint, axis: usize) -> f32 {
    if axis == 0 { point.x } else { point.y }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn nearest_neighbor_route_visits_every_point_once() {
        let points = [
            NormalizedPoint { x: 0.0, y: 0.0 },
            NormalizedPoint { x: 0.8, y: 0.0 },
            NormalizedPoint { x: 0.1, y: 0.0 },
        ];

        let route = NearestNeighborOptimizer.optimize(&points);
        let unique = route.iter().copied().collect::<HashSet<_>>();

        assert_eq!(route, vec![0, 2, 1]);
        assert_eq!(unique.len(), points.len());
    }

    #[test]
    fn two_opt_keeps_route_valid() {
        let points = [
            NormalizedPoint { x: 0.0, y: 0.0 },
            NormalizedPoint { x: 1.0, y: 0.0 },
            NormalizedPoint { x: 1.0, y: 1.0 },
            NormalizedPoint { x: 0.0, y: 1.0 },
        ];

        let route = TwoOptOptimizer { max_passes: 4 }.optimize(&points);
        let unique = route.iter().copied().collect::<HashSet<_>>();

        assert_eq!(route.len(), points.len());
        assert_eq!(unique.len(), points.len());
    }
}
