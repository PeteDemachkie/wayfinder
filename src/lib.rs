pub mod config;
pub mod geometry;
pub mod render;
mod rng;
pub mod route;
pub mod stipple;

pub use config::{AppConfig, RenderConfig, StippleConfig, load_config};
pub use geometry::{NormalizedPoint, PixelPoint};
pub use render::{
    render_stipple_image, render_stipple_into_line_drawing, render_stipple_into_tsp_line_drawing,
    render_stipple_route,
};
pub use route::{
    NearestNeighborOptimizer, RouteMethod, RouteOptimizer, RouteOptions, TwoOptOptimizer,
};
pub use stipple::{SamplingMode, StippleError, StippleMethod, StippleOptions, stipple_from_luma};
