use std::fs;
use std::path::Path;

use wayfinder::{
    NearestNeighborOptimizer, NormalizedPoint, RouteOptimizer, StippleMethod, StippleOptions,
    TwoOptOptimizer, stipple_from_luma,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = Path::new("assets/example.png");
    let image = image::open(input)?.to_luma8();
    let out_dir = Path::new("target/wayfinder_examples");
    fs::create_dir_all(out_dir)?;

    let methods = [
        StippleMethod::WeightedPoisson,
        StippleMethod::VoronoiRelaxed,
        StippleMethod::FloydSteinberg,
        StippleMethod::EdgeWeighted,
    ];

    for method in methods {
        let points = stipple_from_luma(
            &image,
            StippleOptions {
                points: 2_000,
                mode: method,
                lloyd_iterations: 2,
                ..StippleOptions::default()
            },
        )?;

        write_points_svg(
            &out_dir.join(format!("{method:?}_points.svg")),
            &points,
            image.width(),
            image.height(),
        )?;

        let nearest_route = NearestNeighborOptimizer.optimize(&points);
        write_route_svg(
            &out_dir.join(format!("{method:?}_nearest.svg")),
            &points,
            &nearest_route,
            image.width(),
            image.height(),
        )?;

        let two_opt_route = TwoOptOptimizer { max_passes: 2 }.optimize(&points);
        write_route_svg(
            &out_dir.join(format!("{method:?}_two_opt.svg")),
            &points,
            &two_opt_route,
            image.width(),
            image.height(),
        )?;
    }

    Ok(())
}

fn write_points_svg(
    path: &Path,
    points: &[NormalizedPoint],
    width: u32,
    height: u32,
) -> std::io::Result<()> {
    let mut svg = svg_header(width, height);
    for point in points {
        let x = point.x * width as f32;
        let y = point.y * height as f32;
        svg.push_str(&format!(r#"<circle cx="{x:.2}" cy="{y:.2}" r="0.7"/>"#));
    }
    svg.push_str("</svg>\n");
    fs::write(path, svg)
}

fn write_route_svg(
    path: &Path,
    points: &[NormalizedPoint],
    route: &[usize],
    width: u32,
    height: u32,
) -> std::io::Result<()> {
    let mut svg = svg_header(width, height);
    svg.push_str(r#"<polyline fill="none" stroke="black" stroke-width="0.35" points=""#);
    for &index in route {
        let point = points[index];
        svg.push_str(&format!(
            "{:.2},{:.2} ",
            point.x * width as f32,
            point.y * height as f32
        ));
    }
    svg.push_str(r#""/>"#);
    svg.push_str("</svg>\n");
    fs::write(path, svg)
}

fn svg_header(width: u32, height: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" style="background:white">"#
    )
}
