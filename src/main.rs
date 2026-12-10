use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf};

mod mcp;
mod vision;
mod glb;

#[derive(Parser)]
#[command(name="modatrix", version, about="Rust-native visual feedback bridge for 3D assets")]
struct Cli { #[command(subcommand)] command: Command }
#[derive(Subcommand)]
enum Command {
    /// Validate a binary glTF container without modifying it.
    ValidateGlb { input: PathBuf },
    /// Compare two binary masks and emit deterministic metrics.
    CompareMasks { reference: PathBuf, candidate: PathBuf },
    /// Run the MCP JSON-RPC server over stdio.
    Mcp,
}
fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::ValidateGlb { input } => {
            let bytes=fs::read(&input)?; let report=glb::validate(&bytes)?;
            println!("{}",serde_json::to_string_pretty(&report)?);
        }
        Command::CompareMasks { reference, candidate } => {
            let a=vision::read_pgm(&fs::read(reference)?)?;
            let b=vision::read_pgm(&fs::read(candidate)?)?;
            anyhow::ensure!(a.width==b.width && a.height==b.height,"mask dimensions differ");
            println!("{}",serde_json::to_string_pretty(&vision::compare_masks(&a,&b))?);
        }
        Command::Mcp => mcp::serve()?,
    }
    Ok(())
}
