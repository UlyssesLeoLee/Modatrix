use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "modatrix-vision", about = "Rust-native 2D/3D visual calibration and review")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Calibrate a camera, render a static GLB scene and generate a review image bundle.
    Review {
        #[arg(long)]
        model: PathBuf,
        #[arg(long)]
        reference: PathBuf,
        #[arg(long)]
        calibration: PathBuf,
        #[arg(long, default_value = "artifacts/review")]
        out: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Review { model, reference, calibration, out } => {
            let manifest = ff3d_vision::review::run_review(&model, &reference, &calibration, &out)?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
        }
    }
    Ok(())
}
