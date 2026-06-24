# Wayfinder Architecture And Strategy Guide

This guide explains how Wayfinder works at two levels:

- the Rust architecture: where data flows through the project and why the modules are shaped the way they are
- the image/geometry strategies: how the stipple points and line drawings are generated, and how the config knobs affect quality and runtime

The intended reader is comfortable with Rust structs, enums, modules, `Result`, and slices, but does not need prior knowledge of stippling, dithering, Poisson sampling, Sobel filters, KD-trees, or TSP heuristics.

## Big Picture

Wayfinder turns an input image into an output preview image. Internally, it does this in three stages:

1. Load the input image and convert it to grayscale.
2. Generate stipple points from the grayscale image.
3. Render those points either as dots or as a routed line drawing.

The CLI is intentionally small:

```sh
wayfinder <INPUT_IMAGE> <CONFIG_FILE>
wayfinder <INPUT_IMAGE> <OUTPUT_IMAGE> <CONFIG_FILE>
```

All algorithm choices live in a TOML config file. That matters because most choices are mutually exclusive: an image should use one stippling strategy at a time, and a render should be either dots or one routing strategy. The parser enforces that shape instead of letting invalid combinations drift deeper into the program.

## Project Map

`src/main.rs`

The binary entry point. It parses positional arguments, loads config, opens the image, runs stippling, renders the result, and saves the output file.

`src/config.rs`

Parses TOML into typed config. It uses `serde` and `toml`, then converts raw optional tables into concrete `StippleOptions` and `RenderConfig`. This is where invalid combinations are rejected.

`src/stipple.rs`

Contains the stipple point generators. The public entry point is `stipple_from_luma(&GrayImage, StippleOptions) -> Result<Vec<NormalizedPoint>, StippleError>`.

`src/route.rs`

Contains route optimizers. A route is represented as `Vec<usize>`, where each item is an index into the point list. This avoids copying points while optimizing order.

`src/render.rs`

Converts points into pixels and writes either dot previews or line previews into an `image::GrayImage`.

`src/geometry.rs`

Defines the two point types:

- `NormalizedPoint`: standard stipple coordinate, with `x` and `y` in `0.0..1.0`
- `PixelPoint`: concrete image pixel coordinate, used only when rendering

`src/rng.rs`

A small deterministic `XorShift64` generator used so seeded algorithms produce repeatable output without pulling in a larger RNG dependency.

`configs/*.toml`

Ready-to-run strategy presets. Each file explains what it is good and bad at.

`examples/`

Small binaries for generating SVG comparisons and routing timing output.

`benches/routing_performance.rs`

A dependency-free benchmark-style executable for nearest-neighbor and 2-opt routing cost.

## Data Flow

At runtime, the main binary does this:

```text
CLI args
  -> load_config(...)
  -> image::open(...).to_luma8()
  -> stipple_from_luma(...)
  -> render_stipple_image(...) or render_stipple_route(...)
  -> output.save(...)
```

The stipple stage always returns normalized points. This is useful because the point cloud is independent of output image dimensions. Rendering is the only place normalized coordinates become pixels.

## Config Shape

A config has global fields, one stipple strategy, and one render strategy:

```toml
points = 12000
seed = 42

[stipple.weighted_poisson]
poisson_attempts = 24

[render.route.two_opt]
passes = 4
```

The important parser rule is: exactly one `[stipple.*]` table and exactly one `[render.*]` table must exist. If `[render.route]` is used, exactly one route strategy must exist under it.

Valid render choices:

```toml
[render.dots]
```

or:

```toml
[render.route.nearest_neighbor]
```

or:

```toml
[render.route.two_opt]
passes = 4
```

This structure prevents impossible states like asking for dots and routed lines at the same time.

## Stipple Strategies

### Weighted Poisson

Config:

```toml
[stipple.weighted_poisson]
poisson_attempts = 24
```

Weighted Poisson disk sampling creates dots that try not to crowd each other. Imagine every dot has a personal-space bubble. In dark regions, the bubble is smaller, so more dots can fit. In light regions, the bubble is larger, so dots are sparser.

Implementation notes:

- The source image is converted into a `WeightedImage`, where black pixels have high weight and white pixels have zero weight.
- A first point is sampled from the weighted image.
- The algorithm keeps an active list of points and tries to spawn new points in rings around active points.
- A spatial grid stores point indices so nearby-point checks do not scan every existing point.
- The radius is computed from darkness: darker areas get a smaller minimum distance.

Quality:

- Usually the best general-purpose stipple look.
- Avoids clumps better than pure random sampling.
- Good for dots and plotter-style paths.

Runtime:

- Roughly grows with `points * poisson_attempts`, though failed attempts increase in crowded images.
- The spatial grid keeps neighbor checks local.

Knobs:

- `points`: more points means more detail and longer runtime.
- `poisson_attempts`: more attempts can fill hard-to-reach areas and slightly improve evenness.

Marginal returns:

- `poisson_attempts` around `20-32` is usually enough.
- Above `40`, runtime often rises more than visible quality.
- If increasing `points` no longer reveals new image detail, the route/render stage will get slower without much visual benefit.

Recommended use:

- Start here for most images.
- Use `render.dots` while tuning, then switch to `render.route.two_opt` if you need a line path.

### Voronoi Relaxed

Config:

```toml
[stipple.voronoi_relaxed]
iterations = 6
```

Voronoi/Lloyd relaxation starts with a point cloud and repeatedly nudges each point toward the center of the image area that belongs to it. In this implementation, those centers are weighted by darkness, so points drift toward dark mass.

Implementation notes:

- The initial points come from weighted random sampling.
- The image is sampled on a stride to avoid visiting too many pixels for large images.
- `PointBins` groups points into local bins.
- For each sampled image pixel, the nearest nearby point gets weighted centroid mass.
- Each point moves toward its accumulated weighted centroid.

This is an approximation, not exact Voronoi polygon construction. That keeps the code simpler and cheaper.

Quality:

- Produces smoother, calmer point distributions.
- Good for portraits and soft tonal images.
- Can blur tiny detail if over-relaxed.

Runtime:

- Approximately proportional to `iterations * sampled_pixels`.
- More points also increase nearest-point assignment cost, though local bins keep it contained.

Knobs:

- `iterations`: more rounds make the distribution smoother.
- `points`: controls detail and density.

Marginal returns:

- `3-6` iterations usually captures most of the benefit.
- Above `8`, changes tend to become subtle unless the initial distribution was poor.
- Too many iterations can make the result feel overly uniform and less faithful to sharp details.

Recommended use:

- Portrait-like images, soft gradients, and dot-only output.
- Pairing with heavy 2-opt can be slow because the point clouds are often dense and smooth.

### Floyd-Steinberg

Config:

```toml
[stipple.floyd_steinberg]
threshold = 128.0
scale = 1
```

Floyd-Steinberg is a dithering algorithm. It walks through the image pixel by pixel, turns each pixel either black or white, then pushes the quantization error into neighboring pixels. The black pixels become stipple points.

Implementation notes:

- The image may be downsampled by `scale` first.
- Each working pixel is compared against `threshold`.
- Error is diffused to neighbors using the classic weights:
  - right: `7/16`
  - bottom-left: `3/16`
  - bottom: `5/16`
  - bottom-right: `1/16`
- If too many black pixels are generated, `take_evenly` reduces the count to `points`.

Quality:

- Crisp and high-contrast.
- Looks like newspaper print, old computer art, or halftone-ish dithering.
- Less organic than Poisson or Voronoi.

Runtime:

- Very fast relative to Poisson or Lloyd relaxation.
- Mostly proportional to image pixels after downsampling.

Knobs:

- `threshold`: lower means fewer black pixels; higher means more black pixels.
- `scale`: larger values process fewer working pixels and create coarser output.
- `points`: caps the final extracted point count if dithering produces too many.

Marginal returns:

- `scale = 1` gives maximum detail but can create many points.
- `scale = 2` is a strong practical default for faster, cleaner previews.
- `scale > 4` often becomes visibly blocky unless that is the desired style.
- Threshold changes around `110-150` are usually meaningful; beyond that you often just crush the image too white or too black.

Recommended use:

- When you want a deliberate dither texture.
- When performance matters more than smooth stipple spacing.

### Edge Weighted

Config:

```toml
[stipple.edge_weighted]
edge_bias = 0.75
```

Edge-weighted sampling tries to preserve contours. It computes where the image changes quickly, blends that edge strength with darkness, and samples unique pixels from the blended weight map.

Implementation notes:

- The base darkness map comes from luminance.
- Sobel filtering estimates edge magnitude.
- Edge magnitude is normalized by the strongest edge in the image.
- `edge_bias` controls the blend:
  - `0.0`: use only darkness
  - `1.0`: use only edge strength
- Sampling uses a cumulative weight table and avoids duplicate pixels.

Quality:

- Good for faces, outlines, hair, silhouettes, and objects with important contours.
- Can make flat dark regions look underfilled if edge bias is too high.

Runtime:

- Sobel pass is linear in image pixels.
- Sampling cost grows with `points`; duplicate rejection can add overhead if asking for more points than useful unique weighted pixels.

Knobs:

- `edge_bias`: higher means more contour preservation and less tonal fill.
- `points`: more points can restore tonal regions while keeping edges strong.

Marginal returns:

- `edge_bias` around `0.6-0.8` is often the sweet spot for portraits and line-heavy images.
- Above `0.85`, output may become mostly outlines.
- Below `0.4`, the result behaves more like normal darkness-weighted sampling.

Recommended use:

- Feature-heavy images where normal stippling loses important shapes.
- Pair with `nearest_neighbor` when you want a fast contour-following route.

## Rendering Strategies

### Dots

Config:

```toml
[render.dots]
```

Dots rendering simply converts each `NormalizedPoint` into a `PixelPoint` and sets that pixel black on a white `GrayImage`.

Quality:

- Best for judging whether the stipple generator is doing the right thing.
- No route artifacts.

Runtime:

- Very fast, roughly proportional to number of points.

Marginal returns:

- Once dots are closer than a pixel or visually merge together, more points do not help the preview much.

### Nearest Neighbor Route

Config:

```toml
[render.route.nearest_neighbor]
```

Nearest-neighbor routing starts at the first point, repeatedly finds the closest unvisited point, and connects to it.

Implementation notes:

- The route optimizer returns point indices instead of moving points around.
- A KD-tree accelerates nearest-neighbor searches.
- Ties are deterministic by point index.
- Rendering deduplicates pixel points first, then draws line segments with Bresenham-style rasterization in `PixelPoint::points_between`.

Quality:

- Fast and usually decent.
- Can make ugly long jumps when the route gets trapped away from remaining points.

Runtime:

- Much faster than 2-opt at high point counts.
- KD-tree construction and local searches make it practical for large point sets.

Marginal returns:

- Good enough for previews and high point counts.
- If route quality is visibly poor, switch to 2-opt rather than trying to tune nearest-neighbor itself.

### Two Opt Route

Config:

```toml
[render.route.two_opt]
passes = 4
```

2-opt improves a route by looking at pairs of edges. If reversing the segment between those edges makes the route shorter, it reverses that segment. This often removes crossings.

Implementation notes:

- Wayfinder first builds a nearest-neighbor route.
- It then runs a bounded number of 2-opt passes.
- Each pass scans many edge pairs and reverses segments when beneficial.

Quality:

- Cleaner line drawings than nearest-neighbor.
- Especially useful for plotter-style output.

Runtime:

- Expensive. The current implementation is practical but still pairwise-heavy.
- Cost grows roughly with `points^2 * passes`.

Knobs:

- `passes`: maximum improvement rounds.

Marginal returns:

- `2-4` passes usually remove the obvious bad crossings.
- `5-8` can improve difficult routes, but runtime rises quickly.
- Above `8`, improvement is often small unless the point count is low.

Recommended use:

- Use for final-ish outputs.
- Avoid high point counts plus high pass counts during exploration.

## Global Config Knobs

### `points`

Controls target density for most methods.

Quality effect:

- More points capture more tonal detail and finer features.
- Too many points can make the output muddy, especially in line-rendered mode.

Runtime effect:

- Dot rendering is close to linear in points.
- Weighted Poisson gets slower as point count rises and space fills.
- Voronoi relaxation gets slower because more points participate in assignment.
- 2-opt routing gets much slower as point count rises.

Practical ranges:

- Quick previews: `1000-4000`
- Useful artwork previews: `6000-12000`
- Dense final dots: `15000-30000`
- Routed line drawings: usually keep lower than dot-only outputs, often `4000-12000`

Marginal returns:

- If increasing points mainly darkens existing regions instead of revealing new structure, stop.
- For routed output, line clutter often appears before dot quality stops improving.

### `seed`

Controls deterministic randomness.

Quality effect:

- Different seeds produce different point arrangements with the same overall strategy.
- Useful when one output has an awkward artifact.

Runtime effect:

- No meaningful runtime effect.

Marginal returns:

- Trying a few seeds can help.
- Searching dozens of seeds is usually less useful than changing method or point count.

## Current Presets

`configs/weighted_poisson_dots.toml`

Best for clean dot artwork. Uses weighted Poisson and dot rendering. Start here if you mainly care about stipple quality.

`configs/weighted_poisson_two_opt.toml`

Best for a balanced plotter-style route. Uses weighted Poisson plus 2-opt. Good final-output candidate, but slower than dots or nearest-neighbor.

`configs/voronoi_portrait.toml`

Best for smooth portrait-like outputs. Uses relaxation and 2-opt. Strong quality, but more expensive.

`configs/floyd_steinberg_dither.toml`

Best for crisp dither texture. Uses Floyd-Steinberg and 2-opt. The output style is intentionally structured, not organic.

`configs/edge_weighted_nearest.toml`

Best for preserving contours quickly. Uses edge-weighted points and nearest-neighbor routing. Good for feature-heavy images, less ideal for shortest paths.

## Practical Tuning Workflow

1. Start with `weighted_poisson_dots.toml`.
2. Tune `points` until the dot preview has enough detail.
3. If contours are weak, try `edge_weighted_nearest.toml`.
4. If the dots look too noisy, try `voronoi_portrait.toml`.
5. If the style should be graphic/pixel-like, try `floyd_steinberg_dither.toml`.
6. Once the point cloud looks good, switch to a route config.
7. For routes, first try nearest-neighbor for speed, then 2-opt for final cleanup.

The most important habit is to tune point generation before tuning routing. A route optimizer cannot fix a bad point cloud; it can only connect it more cleanly.

## Performance Expectations

The benchmark target gives a rough routing sanity check:

```sh
cargo bench --bench routing_performance
```

The example comparison generator writes SVGs under `target/wayfinder_examples`:

```sh
cargo run --example algorithm_combinations --release
```

Use `--release` for real runs. Debug builds are often misleadingly slow, especially for routing and relaxation.

## Implementation Caveats

- Voronoi relaxation is approximate. It uses local bins and sampled pixels rather than exact Voronoi polygons.
- Weighted Poisson uses a radius derived from the requested point count and image darkness. It may return fewer than requested points if the active list dies out before the target is reached.
- Floyd-Steinberg may generate more black pixels than requested; the implementation evenly subsamples when needed.
- Edge-weighted sampling avoids duplicate pixels, so extreme point counts can hit diminishing returns on small or sparse images.
- 2-opt is bounded by pass count. It is a heuristic, not a guarantee of the mathematically shortest path.

These tradeoffs are intentional: the project favors understandable, dependency-light, deterministic implementations that are fast enough for interactive exploration.
