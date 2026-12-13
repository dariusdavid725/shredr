use clap::{Parser, ValueEnum};
use devclean_core::{ScanOptions, scan};
use std::{
    io::IsTerminal,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, ValueEnum)]
enum Format {
    Text,
    Json,
}

#[derive(Parser)]
#[command(version, about = "Read-only developer storage radar")]
enum Cli {
    /// Inspect a directory without modifying it
    Scan {
        root: PathBuf,
        #[arg(long, default_value_t = 90)]
        stale_days: u32,
        #[arg(long, value_enum, default_value = "text")]
        format: Format,
    },
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Cli::Scan {
        root,
        stale_days,
        format,
    } = Cli::parse();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))?;
    let progress = |n| {
        if std::io::stderr().is_terminal() {
            eprint!("\r{n} directories visited...")
        }
    };
    let report = scan(
        &root,
        ScanOptions {
            cancel: &cancel,
            stale_days,
            progress: &progress,
        },
    )?;
    if std::io::stderr().is_terminal() {
        eprintln!()
    }
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        Format::Text => {
            for p in &report.projects {
                println!(
                    "{} [{}] {} | last source edit: {}",
                    p.path,
                    p.ecosystems.join(", "),
                    p.staleness,
                    p.last_source_edit
                        .map(|t| t.to_rfc3339())
                        .unwrap_or_else(|| "unknown".into())
                );
                for a in &p.artifacts {
                    println!(
                        "  {} | {} bytes | {:?}: {} | {}",
                        a.relative_path, a.logical_bytes, a.risk, a.reason, a.restore
                    )
                }
            }
            for w in &report.warnings {
                eprintln!("Warning: {w}")
            }
            println!(
                "{} | {} projects ({} stale) | {} files | logical bytes: {} safe, {} caution",
                report.status,
                report.projects.len(),
                report.stale_projects,
                report.files_scanned,
                report.safe_bytes,
                report.caution_bytes
            )
        }
    }
    if report.status == "cancelled" {
        std::process::exit(130)
    }
    Ok(())
}
