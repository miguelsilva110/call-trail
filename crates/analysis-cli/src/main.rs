use std::path::PathBuf;
use std::process::ExitCode;

use analysis::{AnalysisError, AnalysisInput, analyze, default_modules};
use analysis_cli::git::GitSource;
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "call-trail-analyze",
    about = "Print the changes and flows between two commits as JSON"
)]
struct Args {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    base: String,
    #[arg(long, allow_hyphen_values = true)]
    head: String,
    #[arg(long)]
    pretty: bool,
}

fn run(args: &Args) -> Result<String, AnalysisError> {
    let git = GitSource::new(args.repo.clone());
    let diff = git.diff(&args.base, &args.head)?;
    let input = AnalysisInput {
        base: args.base.clone(),
        head: args.head.clone(),
        diff,
    };
    let result = analyze(&input, &git, &default_modules())?;
    let json = if args.pretty {
        serde_json::to_string_pretty(&result)
    } else {
        serde_json::to_string(&result)
    };
    json.map_err(|e| AnalysisError::Source(e.to_string()))
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
