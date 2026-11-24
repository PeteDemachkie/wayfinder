use std::collections::HashSet;

use image::{GrayImage, ImageBuffer, Luma};

use crate::geometry::{NormalizedPoint, PixelPoint};
use crate::route::{RouteMethod, RouteOptions, optimize_route};

/// Render normalized stipple points as black pixels on a white grayscale image.
pub fn render_stipple_image(points: &[NormalizedPoint], width: u32, height: u32) -> GrayImage {
    let mut output = ImageBuffer::from_pixel(width, height, Luma([255]));

    for point in points {
        let PixelPoint { x, y } = point.to_pixel(width, height);

        if x < width && y < height {
            output.put_pixel(x, y, Luma([0]));
        }
    }

    output
}

/// Draw lines by repeatedly connecting the current point to the closest unvisited point.
pub fn render_stipple_into_line_drawing(
    points: &[NormalizedPoint],
    width: u32,
    height: u32,
) -> GrayImage {
    render_stipple_route(
        points,
        width,
        height,
        RouteOptions {
            method: RouteMethod::NearestNeighbor,
            ..RouteOptions::default()
        },
    )
}

/// Draw lines with nearest-neighbor routing refined by bounded 2-opt.
pub fn render_stipple_into_tsp_line_drawing(
    points: &[NormalizedPoint],
    width: u32,
    height: u32,
) -> GrayImage {
    render_stipple_route(points, width, height, RouteOptions::default())
}

pub fn render_stipple_route(
    points: &[NormalizedPoint],
    width: u32,
    height: u32,
    route_options: RouteOptions,
) -> GrayImage {
    let pixels = points_to_unique_pixels(points, width, height);
    let normalized = pixels
        .iter()
        .map(|point| point.to_normalized(width, height))
        .collect::<Vec<_>>();
    let route = optimize_route(&normalized, route_options);
    let path = route
        .into_iter()
        .map(|index| pixels[index])
        .collect::<Vec<_>>();

    render_pixel_path(&path, width, height)
}

pub fn render_stipple_left_to_right_line(
    points: &[NormalizedPoint],
    width: u32,
    height: u32,
) -> GrayImage {
    let mut path = points_to_unique_pixels(points, width, height);
    path.sort_unstable_by(|a, b| a.x.cmp(&b.x).then_with(|| a.y.cmp(&b.y)));

    render_pixel_path(&path, width, height)
}

pub fn overlay_stipple_images(layers: &[GrayImage], width: u32, height: u32) -> GrayImage {
    let mut output = ImageBuffer::from_pixel(width, height, Luma([255]));

    for layer in layers {
        for y in 0..height.min(layer.height()) {
            for x in 0..width.min(layer.width()) {
                let value = output.get_pixel(x, y)[0].min(layer.get_pixel(x, y)[0]);
                output.put_pixel(x, y, Luma([value]));
            }
        }
    }

    output
}

fn points_to_unique_pixels(points: &[NormalizedPoint], width: u32, height: u32) -> Vec<PixelPoint> {
    let mut seen = HashSet::new();
    let mut pixels = Vec::with_capacity(points.len());

    for point in points {
        let pixel = point.to_pixel(width, height);
        if seen.insert(pixel) {
            pixels.push(pixel);
        }
    }

    pixels
}

fn render_pixel_path(path: &[PixelPoint], width: u32, height: u32) -> GrayImage {
    let mut output = ImageBuffer::from_pixel(width, height, Luma([255]));

    if path.is_empty() {
        return output;
    }

    for segment in path.windows(2) {
        for point in segment[0].points_between(segment[1]) {
            if point.x < width && point.y < height {
                output.put_pixel(point.x, point.y, Luma([0]));
            }
        }
    }

    if path.len() == 1 {
        let point = path[0];
        if point.x < width && point.y < height {
            output.put_pixel(point.x, point.y, Luma([0]));
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_marks_point_pixels() {
        let image = render_stipple_image(&[NormalizedPoint { x: 0.5, y: 0.5 }], 4, 4);

        assert_eq!(image.get_pixel(2, 2)[0], 0);
        assert_eq!(image.get_pixel(0, 0)[0], 255);
    }

    #[test]
    fn line_drawing_connects_nearest_unvisited_points() {
        let points = [
            PixelPoint { x: 0, y: 0 }.to_normalized(5, 5),
            PixelPoint { x: 4, y: 0 }.to_normalized(5, 5),
            PixelPoint { x: 1, y: 0 }.to_normalized(5, 5),
        ];

        let image = render_stipple_into_line_drawing(&points, 5, 5);

        assert_eq!(image.get_pixel(0, 0)[0], 0);
        assert_eq!(image.get_pixel(1, 0)[0], 0);
        assert_eq!(image.get_pixel(2, 0)[0], 0);
        assert_eq!(image.get_pixel(3, 0)[0], 0);
        assert_eq!(image.get_pixel(4, 0)[0], 0);
    }

    #[test]
    fn tsp_line_drawing_renders_a_path() {
        let points = [
            NormalizedPoint { x: 0.1, y: 0.1 },
            NormalizedPoint { x: 0.8, y: 0.1 },
            NormalizedPoint { x: 0.8, y: 0.8 },
            NormalizedPoint { x: 0.1, y: 0.8 },
        ];

        let image = render_stipple_into_tsp_line_drawing(&points, 10, 10);

        assert_eq!(image.get_pixel(1, 1)[0], 0);
        assert_eq!(image.get_pixel(8, 8)[0], 0);
    }

    #[test]
    fn left_to_right_line_sorts_points_before_drawing() {
        let points = [
            PixelPoint { x: 4, y: 0 }.to_normalized(5, 5),
            PixelPoint { x: 0, y: 0 }.to_normalized(5, 5),
            PixelPoint { x: 2, y: 0 }.to_normalized(5, 5),
        ];

        let image = render_stipple_left_to_right_line(&points, 5, 5);

        assert_eq!(image.get_pixel(0, 0)[0], 0);
        assert_eq!(image.get_pixel(1, 0)[0], 0);
        assert_eq!(image.get_pixel(2, 0)[0], 0);
        assert_eq!(image.get_pixel(3, 0)[0], 0);
        assert_eq!(image.get_pixel(4, 0)[0], 0);
    }

    #[test]
    fn overlay_uses_darkest_pixels() {
        let first = render_stipple_image(&[PixelPoint { x: 0, y: 0 }.to_normalized(3, 3)], 3, 3);
        let second = render_stipple_image(&[PixelPoint { x: 2, y: 2 }.to_normalized(3, 3)], 3, 3);

        let image = overlay_stipple_images(&[first, second], 3, 3);

        assert_eq!(image.get_pixel(0, 0)[0], 0);
        assert_eq!(image.get_pixel(2, 2)[0], 0);
        assert_eq!(image.get_pixel(1, 1)[0], 255);
    }
}
