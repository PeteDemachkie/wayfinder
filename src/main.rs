use std::path::PathBuf;

use wayfinder::{
    RenderConfig, load_config, overlay_stipple_images, render_stipple_image,
    render_stipple_left_to_right_line, render_stipple_route, stipple_from_luma,
};

#[derive(Debug)]
struct Cli {
    input_image: PathBuf,
    output_image: PathBuf,
    config_file: PathBuf,
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{}", Cli::usage());
        return;
    }

    if let Err(error) = run(args) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run(args: impl IntoIterator<Item = String>) -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse(args)?;
    let config = load_config(&cli.config_file)?;
    let image = image::open(&cli.input_image)?.to_luma8();
    let layer_outputs = config
        .layers
        .into_iter()
        .map(|layer| {
            let points = stipple_from_luma(&image, layer.stipple)?;
            let output = match layer.render {
                RenderConfig::Dots => render_stipple_image(&points, image.width(), image.height()),
                RenderConfig::Route(route_options) => {
                    render_stipple_route(&points, image.width(), image.height(), route_options)
                }
                RenderConfig::LeftToRightLine => {
                    render_stipple_left_to_right_line(&points, image.width(), image.height())
                }
            };

            Ok::<_, Box<dyn std::error::Error>>(output)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let output = overlay_stipple_images(&layer_outputs, image.width(), image.height());

    output.save(cli.output_image)?;

    Ok(())
}

impl Cli {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let args = args.into_iter().collect::<Vec<_>>();

        if args.iter().any(|arg| arg.starts_with('-')) {
            return Err(
                "only positional arguments are supported; use a TOML config file for options"
                    .to_string(),
            );
        }

        let (input_image, output_image, config_file) = match args.as_slice() {
            [input, config] => (
                PathBuf::from(input),
                PathBuf::from("output.png"),
                PathBuf::from(config),
            ),
            [input, output, config] => (
                PathBuf::from(input),
                PathBuf::from(output),
                PathBuf::from(config),
            ),
            _ => return Err(Self::usage()),
        };

        Ok(Self {
            input_image,
            output_image,
            config_file,
        })
    }

    fn usage() -> String {
        "\
usage:
  wayfinder <INPUT_IMAGE> <CONFIG_FILE>
  wayfinder <INPUT_IMAGE> <OUTPUT_IMAGE> <CONFIG_FILE>

All stippling and routing options live in the TOML config file.
Example:
  wayfinder assets/example.png output.png configs/weighted_poisson_two_opt.toml"
            .to_string()
    }
}
