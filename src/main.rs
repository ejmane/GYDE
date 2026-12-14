use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;

use rebuild::ai::AiClient;
use rebuild::cache::Cache;
use rebuild::config::{self, Config};
use rebuild::guide;
use rebuild::pipeline::Pipeline;
use rebuild::scan;
use rebuild::util::human_bytes;

#[derive(Parser, Debug)]
#[command(
    name = "rebuild",
    version,
    about = "Turn an existing app into a step-by-step guide for rebuilding it yourself",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    run: RunArgs,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Write a commented config.toml template
    Init {
        /// Overwrite an existing config.toml
        #[arg(long)]
        force: bool,
    },
    /// Show what would be sent to the AI (secret filtering report only)
    Scan {
        path: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        /// Print the full report as JSON
        #[arg(long)]
        json: bool,
        /// List every excluded file
        #[arg(long)]
        verbose: bool,
    },
}

#[derive(Args, Debug)]
struct RunArgs {
    /// Path to the app you want to learn from
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Where to write the guide
    #[arg(long)]
    out: Option<PathBuf>,
    /// Config file to use
    #[arg(long)]
    config: Option<PathBuf>,
    /// openai | anthropic | gemini | ollama
    #[arg(long)]
    provider: Option<String>,
    /// Model name
    #[arg(long)]
    model: Option<String>,
    /// API base URL (for OpenAI-compatible endpoints)
    #[arg(long)]
    base_url: Option<String>,
    /// Only look at these paths (can be repeated)
    #[arg(long)]
    focus: Vec<String>,
    /// Maximum number of generated steps
    #[arg(long)]
    max_steps: Option<usize>,
    /// Send the code without asking for confirmation
    #[arg(long)]
    yes: bool,
    /// Scan and report, but do not call the AI
    #[arg(long)]
    dry_run: bool,
    /// Do not open the generated guide in a browser
    #[arg(long)]
    no_browser: bool,
    /// Print more detail
    #[arg(long)]
    verbose: bool,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("\nerror: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Init { force }) => init_config(force),
        Some(Command::Scan {
            path,
            config,
            json,
            verbose,
        }) => {
            let (cfg, _) = Config::load(config.as_deref())?;
            let report = scan::scan(&path, &cfg)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_scan_report(&report, verbose);
            }
            Ok(())
        }
        None => run_guide(cli.run),
    }
}

fn init_config(force: bool) -> Result<()> {
    let path = PathBuf::from(config::CONFIG_FILE);
    if path.exists() && !force {
        bail!(
            "{} already exists (use --force to overwrite)",
            path.display()
        );
    }
    std::fs::write(&path, config::CONFIG_TEMPLATE)
        .with_context(|| format!("writing {}", path.display()))?;
    println!("Wrote {}", path.display());
    println!("Next: add your AI key, then run `rebuild <path-to-app>`.");
    Ok(())
}

fn run_guide(args: RunArgs) -> Result<()> {
    let (mut cfg, config_path) = Config::load(args.config.as_deref())?;
    if let Some(path) = &config_path {
        if args.verbose {
            eprintln!("Using config {}", path.display());
        }
    }

    if let Some(provider) = args.provider {
        cfg.ai.provider = provider;
    }
    if let Some(model) = args.model {
        cfg.ai.model = model;
    }
    if let Some(base_url) = args.base_url {
        cfg.ai.base_url = Some(base_url);
    }
    if let Some(max_steps) = args.max_steps {
        cfg.guide.max_steps = max_steps;
    }
    if let Some(out) = args.out {
        cfg.output.dir = out;
    }
    if args.no_browser {
        cfg.output.open_browser = false;
    }
    if !args.focus.is_empty() {
        cfg.scan.focus = args.focus;
    }

    let root = args.path;
    if !root.exists() {
        bail!("path does not exist: {}", root.display());
    }

    print!("Rebuild · scanning {} ...\r", root.display());
    let _ = std::io::stdout().flush();
    let report = scan::scan(&root, &cfg)?;
    println!("{}", " ".repeat(60));
    if report.files.is_empty() {
        bail!("no readable source files found in {}", root.display());
    }
    print_scan_report(&report, args.verbose);

    if args.dry_run {
        println!("\nDry run: nothing was sent to the AI.");
        return Ok(());
    }

    let ai = AiClient::from_config(&cfg.ai)?;
    println!("\nAI: {}", ai.describe());

    let summary = format!(
        "Send {} files (~{} input tokens, {} of text) to the AI?",
        report.files.len(),
        report.estimated_tokens(),
        human_bytes(report.total_chars as u64)
    );
    if !confirm(&summary, args.yes)? {
        bail!("aborted");
    }

    let canonical_root = root
        .canonicalize()
        .with_context(|| format!("cannot access {}", root.display()))?;
    let cache = Cache::new(&canonical_root);
    let pipeline = Pipeline::new(&ai, &cache, &cfg, &canonical_root, &report, args.verbose);
    let analysis = pipeline.run()?;

    let index = guide::write_guide(
        &cfg.output.dir,
        &canonical_root,
        &cfg.ai.model,
        &analysis,
        &report,
        &cfg,
    )?;

    println!("\nGuide written to {}", index.display());
    if cfg.output.open_browser {
        if let Err(err) = open::that(&index) {
            eprintln!("warning: could not open the browser: {err}");
        }
    }
    Ok(())
}

fn print_scan_report(report: &scan::ScanReport, verbose: bool) {
    println!("Scanned {}", report.root);
    println!(
        "  {} files included · {} of text · ~{} input tokens",
        report.files.len(),
        human_bytes(report.total_chars as u64),
        report.estimated_tokens()
    );

    if report.redacted.is_empty() {
        println!("  no secrets detected");
    } else {
        println!("  {} files redacted before sending:", report.redacted.len());
        let limit = if verbose { usize::MAX } else { 8 };
        for entry in report.redacted.iter().take(limit) {
            let kinds = entry
                .counts
                .iter()
                .map(|(kind, count)| format!("{kind} ×{count}"))
                .collect::<Vec<_>>()
                .join(", ");
            println!("    - {} ({})", entry.path, kinds);
        }
        if !verbose && report.redacted.len() > limit {
            println!(
                "    … and {} more (use --verbose)",
                report.redacted.len() - limit
            );
        }
    }

    println!("  {} entries excluded", report.excluded.len());
    if verbose {
        for entry in &report.excluded {
            println!("    - {} ({})", entry.path, entry.reason);
        }
    }
}

fn confirm(prompt: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        bail!("refusing to send code to an AI without confirmation; re-run with --yes");
    }
    eprint!("{prompt} [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
