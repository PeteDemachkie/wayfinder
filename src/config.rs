use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::route::{RouteMethod, RouteOptions};
use crate::stipple::{StippleMethod, StippleOptions};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub stipple: StippleOptions,
    pub layers: Vec<LayerConfig>,
    pub render: RenderConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderConfig {
    Dots,
    Route(RouteOptions),
    LeftToRightLine,
}

#[derive(Debug, Clone)]
pub struct LayerConfig {
    pub stipple: StippleOptions,
    pub render: RenderConfig,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StippleConfig {
    WeightedPoisson(WeightedPoissonConfig),
    VoronoiRelaxed(VoronoiRelaxedConfig),
    FloydSteinberg(FloydSteinbergConfig),
    EdgeWeighted(EdgeWeightedConfig),
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightedPoissonConfig {
    #[serde(default = "default_poisson_attempts")]
    pub poisson_attempts: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoronoiRelaxedConfig {
    #[serde(default = "default_lloyd_iterations")]
    pub iterations: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloydSteinbergConfig {
    #[serde(default = "default_dither_threshold")]
    pub threshold: f32,
    #[serde(default = "default_dither_scale")]
    pub scale: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeWeightedConfig {
    #[serde(default = "default_edge_bias")]
    pub edge_bias: f32,
}

pub fn load_config(path: impl AsRef<Path>) -> Result<AppConfig, ConfigError> {
    let text = fs::read_to_string(path)?;
    let raw = toml::from_str::<RawAppConfig>(&text)?;
    raw.try_into()
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Toml(toml::de::Error),
    Invalid(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Toml(error) => write!(f, "{error}"),
            Self::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        Self::Toml(error)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppConfig {
    #[serde(default = "default_points")]
    points: usize,
    #[serde(default = "default_seed")]
    seed: u64,
    stipple: Option<RawStippleConfig>,
    render: Option<RawRenderConfig>,
    #[serde(default)]
    layers: Vec<RawLayerConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayerConfig {
    #[serde(default = "default_points")]
    points: usize,
    #[serde(default = "default_seed")]
    seed: u64,
    stipple: RawStippleConfig,
    render: RawRenderConfig,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStippleConfig {
    weighted_poisson: Option<WeightedPoissonConfig>,
    voronoi_relaxed: Option<VoronoiRelaxedConfig>,
    floyd_steinberg: Option<FloydSteinbergConfig>,
    edge_weighted: Option<EdgeWeightedConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRenderConfig {
    dots: Option<EmptyConfig>,
    route: Option<RawRouteConfig>,
    left_to_right_line: Option<EmptyConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRouteConfig {
    nearest_neighbor: Option<EmptyConfig>,
    two_opt: Option<TwoOptConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TwoOptConfig {
    #[serde(default = "default_two_opt_passes")]
    passes: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyConfig {}

impl TryFrom<RawAppConfig> for AppConfig {
    type Error = ConfigError;

    fn try_from(raw: RawAppConfig) -> Result<Self, Self::Error> {
        let has_top_level_strategy = raw.stipple.is_some() || raw.render.is_some();

        if has_top_level_strategy && !raw.layers.is_empty() {
            return Err(ConfigError::Invalid(
                "config must use either top-level stipple/render or [[layers]], not both"
                    .to_string(),
            ));
        }

        let layers = if raw.layers.is_empty() {
            if raw.points == 0 {
                return Err(ConfigError::Invalid(
                    "points must be greater than zero".to_string(),
                ));
            }

            let stipple = raw
                .stipple
                .ok_or_else(|| {
                    ConfigError::Invalid(
                        "config must contain a [stipple.*] strategy or [[layers]]".to_string(),
                    )
                })?
                .try_into_options(raw.points, raw.seed)?;
            let render = raw
                .render
                .ok_or_else(|| {
                    ConfigError::Invalid(
                        "config must contain a [render.*] strategy or [[layers]]".to_string(),
                    )
                })?
                .try_into_render()?;

            vec![LayerConfig { stipple, render }]
        } else {
            raw.layers
                .into_iter()
                .enumerate()
                .map(|(index, layer)| layer.try_into_layer(index))
                .collect::<Result<Vec<_>, _>>()?
        };
        let render = if layers.len() == 1 {
            layers[0].render.clone()
        } else {
            RenderConfig::Dots
        };
        let stipple = layers[0].stipple;

        Ok(Self {
            stipple,
            layers,
            render,
        })
    }
}

impl RawLayerConfig {
    fn try_into_layer(self, index: usize) -> Result<LayerConfig, ConfigError> {
        if self.points == 0 {
            return Err(ConfigError::Invalid(format!(
                "layers[{index}].points must be greater than zero"
            )));
        }

        Ok(LayerConfig {
            stipple: self.stipple.try_into_options(self.points, self.seed)?,
            render: self.render.try_into_render()?,
        })
    }
}

impl RawStippleConfig {
    fn try_into_options(self, points: usize, seed: u64) -> Result<StippleOptions, ConfigError> {
        let methods = [
            self.weighted_poisson.is_some(),
            self.voronoi_relaxed.is_some(),
            self.floyd_steinberg.is_some(),
            self.edge_weighted.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count();

        if methods != 1 {
            return Err(ConfigError::Invalid(
                "config must contain exactly one [stipple.*] strategy".to_string(),
            ));
        }

        let mut options = StippleOptions {
            points,
            seed,
            ..StippleOptions::default()
        };

        if let Some(config) = self.weighted_poisson {
            if config.poisson_attempts == 0 {
                return Err(ConfigError::Invalid(
                    "stipple.weighted_poisson.poisson_attempts must be greater than zero"
                        .to_string(),
                ));
            }
            options.mode = StippleMethod::WeightedPoisson;
            options.poisson_attempts = config.poisson_attempts;
        } else if let Some(config) = self.voronoi_relaxed {
            options.mode = StippleMethod::VoronoiRelaxed;
            options.lloyd_iterations = config.iterations;
        } else if let Some(config) = self.floyd_steinberg {
            if !(0.0..=255.0).contains(&config.threshold) {
                return Err(ConfigError::Invalid(
                    "stipple.floyd_steinberg.threshold must be between 0 and 255".to_string(),
                ));
            }
            if config.scale == 0 {
                return Err(ConfigError::Invalid(
                    "stipple.floyd_steinberg.scale must be greater than zero".to_string(),
                ));
            }
            options.mode = StippleMethod::FloydSteinberg;
            options.dither_threshold = config.threshold;
            options.dither_scale = config.scale;
        } else if let Some(config) = self.edge_weighted {
            if !(0.0..=1.0).contains(&config.edge_bias) {
                return Err(ConfigError::Invalid(
                    "stipple.edge_weighted.edge_bias must be between 0.0 and 1.0".to_string(),
                ));
            }
            options.mode = StippleMethod::EdgeWeighted;
            options.edge_bias = config.edge_bias;
        }

        Ok(options)
    }
}

impl RawRenderConfig {
    fn try_into_render(self) -> Result<RenderConfig, ConfigError> {
        let modes = [
            self.dots.is_some(),
            self.route.is_some(),
            self.left_to_right_line.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count();

        if modes != 1 {
            return Err(ConfigError::Invalid(
                "config must contain exactly one [render.*] strategy".to_string(),
            ));
        }

        if self.dots.is_some() {
            Ok(RenderConfig::Dots)
        } else if self.left_to_right_line.is_some() {
            Ok(RenderConfig::LeftToRightLine)
        } else {
            self.route.expect("checked above").try_into_render()
        }
    }
}

impl RawRouteConfig {
    fn try_into_render(self) -> Result<RenderConfig, ConfigError> {
        let methods = [self.nearest_neighbor.is_some(), self.two_opt.is_some()]
            .into_iter()
            .filter(|present| *present)
            .count();

        if methods != 1 {
            return Err(ConfigError::Invalid(
                "config must contain exactly one [render.route.*] strategy".to_string(),
            ));
        }

        if self.nearest_neighbor.is_some() {
            Ok(RenderConfig::Route(RouteOptions {
                method: RouteMethod::NearestNeighbor,
                ..RouteOptions::default()
            }))
        } else {
            let two_opt = self.two_opt.expect("checked above");
            Ok(RenderConfig::Route(RouteOptions {
                method: RouteMethod::TwoOpt,
                two_opt_passes: two_opt.passes,
            }))
        }
    }
}

fn default_points() -> usize {
    StippleOptions::default().points
}

fn default_seed() -> u64 {
    StippleOptions::default().seed
}

fn default_poisson_attempts() -> usize {
    StippleOptions::default().poisson_attempts
}

fn default_lloyd_iterations() -> usize {
    StippleOptions::default().lloyd_iterations
}

fn default_dither_threshold() -> f32 {
    StippleOptions::default().dither_threshold
}

fn default_dither_scale() -> u32 {
    StippleOptions::default().dither_scale
}

fn default_edge_bias() -> f32 {
    StippleOptions::default().edge_bias
}

fn default_two_opt_passes() -> usize {
    RouteOptions::default().two_opt_passes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exactly_one_stipple_and_render_strategy() {
        let raw = toml::from_str::<RawAppConfig>(
            r#"
points = 100
seed = 42

[stipple.weighted_poisson]
poisson_attempts = 20

[render.route.two_opt]
passes = 3
"#,
        )
        .unwrap();

        let config = AppConfig::try_from(raw).unwrap();

        assert_eq!(config.stipple.mode, StippleMethod::WeightedPoisson);
        assert_eq!(config.stipple.poisson_attempts, 20);
        assert_eq!(
            config.render,
            RenderConfig::Route(RouteOptions {
                method: RouteMethod::TwoOpt,
                two_opt_passes: 3
            })
        );
    }

    #[test]
    fn rejects_multiple_stipple_strategies() {
        let raw = toml::from_str::<RawAppConfig>(
            r#"
[stipple.weighted_poisson]

[stipple.edge_weighted]

[render.dots]
"#,
        )
        .unwrap();

        assert!(AppConfig::try_from(raw).is_err());
    }

    #[test]
    fn parses_layered_overlay_config() {
        let raw = toml::from_str::<RawAppConfig>(
            r#"
[[layers]]
points = 12000
seed = 1

[layers.stipple.edge_weighted]
edge_bias = 1.0

[layers.render.dots]

[[layers]]
points = 40000
seed = 2

[layers.stipple.edge_weighted]
edge_bias = 0.25

[layers.render.left_to_right_line]
"#,
        )
        .unwrap();

        let config = AppConfig::try_from(raw).unwrap();

        assert_eq!(config.layers.len(), 2);
        assert_eq!(config.layers[0].stipple.points, 12000);
        assert_eq!(config.layers[0].stipple.edge_bias, 1.0);
        assert_eq!(config.layers[0].render, RenderConfig::Dots);
        assert_eq!(config.layers[1].stipple.points, 40000);
        assert_eq!(config.layers[1].stipple.edge_bias, 0.25);
        assert_eq!(config.layers[1].render, RenderConfig::LeftToRightLine);
    }

    #[test]
    fn bundled_configs_parse() {
        for path in [
            "configs/weighted_poisson_dots.toml",
            "configs/weighted_poisson_two_opt.toml",
            "configs/voronoi_portrait.toml",
            "configs/floyd_steinberg_dither.toml",
            "configs/edge_weighted_nearest.toml",
            "configs/edge_outline_shading_overlay.toml",
        ] {
            load_config(path).unwrap_or_else(|error| panic!("{path}: {error}"));
        }
    }
}
