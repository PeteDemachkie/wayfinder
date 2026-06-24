# Wayfinder

Wayfinder turns an image into stipple coordinates and preview images.

The command line stays intentionally small. Runtime strategy is controlled by a TOML config file so mutually exclusive options, like two different stipple algorithms, can be rejected during config parsing.

## Usage

```sh
cargo run -- <INPUT_IMAGE> <CONFIG_FILE>
cargo run -- <INPUT_IMAGE> <OUTPUT_IMAGE> <CONFIG_FILE>
```

If the output image is omitted, Wayfinder writes `output.png`.

Examples:

```sh
cargo run -- assets/example.png configs/weighted_poisson_dots.toml
cargo run -- assets/example.png wpto_output.png configs/weighted_poisson_two_opt.toml
cargo run -- assets/example.png portrait.png configs/voronoi_portrait.toml
cargo run -- assets/example.png dither.png configs/floyd_steinberg_dither.toml
cargo run -- assets/example.png edges.png configs/edge_weighted_nearest.toml
```

## Config Shape

Each config has one global point/seed section, exactly one stipple strategy, and exactly one render strategy.

```toml
points = 8000
seed = 42

[stipple.weighted_poisson]
poisson_attempts = 24

[render.route.two_opt]
passes = 4
```

Invalid combinations, such as `[stipple.weighted_poisson]` and `[stipple.edge_weighted]` in the same file, are rejected.

## Available Configs

- `configs/weighted_poisson_dots.toml`: best general-purpose stipple preview.
- `configs/weighted_poisson_two_opt.toml`: good plotter-style line drawing.
- `configs/voronoi_portrait.toml`: smoother portrait-like stippling.
- `configs/floyd_steinberg_dither.toml`: crisp dither/newspaper look.
- `configs/edge_weighted_nearest.toml`: preserves contours and feature edges.

Each file includes short comments about what it is optimal and not optimal for.

## Strategy Notes

`weighted_poisson` places dots with spacing rules so they avoid clumping while still getting denser in dark regions.

`voronoi_relaxed` starts with weighted dots and nudges them toward local weighted centroids over several iterations.

`floyd_steinberg` dithers the grayscale image and extracts black dither pixels as points.

`edge_weighted` combines darkness with Sobel edge strength, which helps keep contours and facial features.

For rendering, `render.dots` draws unconnected stipple points. `render.route.nearest_neighbor` draws a fast connected route. `render.route.two_opt` improves a nearest-neighbor route with bounded 2-opt passes.

## Examples And Benchmarks

Generate SVG comparisons:

```sh
cargo run --example algorithm_combinations --release
```

Run the routing benchmark:

```sh
cargo bench --bench routing_performance
```
