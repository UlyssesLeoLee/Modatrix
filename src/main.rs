use clap::{Parser,Subcommand}; use std::{fs,path::PathBuf};
mod glb; mod vision; mod mcp;
#[derive(Parser)] #[command(name="modatrix",version)] struct Cli{#[command(subcommand)] command:Cmd}
#[derive(Subcommand)] enum Cmd{ValidateGlb{input:PathBuf},CompareMasks{reference:PathBuf,candidate:PathBuf},Mcp}
fn main()->anyhow::Result<()>{match Cli::parse().command{Cmd::ValidateGlb{input}=>println!("{}",serde_json::to_string_pretty(&glb::validate(&fs::read(input)?)?)?),Cmd::CompareMasks{reference,candidate}=>{let a=vision::read_pgm(&fs::read(reference)?)?;let b=vision::read_pgm(&fs::read(candidate)?)?;anyhow::ensure!(a.width==b.width&&a.height==b.height,"mask dimensions differ");println!("{}",serde_json::to_string_pretty(&vision::compare(&a,&b))?);},Cmd::Mcp=>mcp::serve()?}Ok(())}
