mod accounts;
mod attribution;
mod parse;
mod parse_run;
mod rereading;
mod serve;
mod shell_command;
mod store;
mod timestamp;
mod transcript_files;
mod transcript_records;
mod transcript_text;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::parse_run::read_new_transcript_lines;
use crate::serve::Site;
use crate::store::Store;

const TRANSCRIPTS_FOLDER_UNDER_HOME: &str = ".claude/projects";
const STORE_FILE_UNDER_HOME: &str = ".reeve/reeve.sqlite";
const DEFAULT_SITE_PORT: u16 = 7333;

#[derive(Parser)]
#[command(
    name = "reeve",
    version,
    about = "accounts for where the time and tokens of agent sessions went, from their transcripts"
)]
struct Reeve {
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        help = "the SQLite file reeve keeps, ~/.reeve/reeve.sqlite when left out"
    )]
    store: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(
        about = "read transcripts into the store, each file from where the last parse of it stopped"
    )]
    Parse {
        #[arg(
            value_name = "TRANSCRIPT_OR_FOLDER",
            help = "a session's .jsonl, which brings its subagents, or a folder of them; ~/.claude/projects when left out"
        )]
        paths: Vec<PathBuf>,
        #[arg(
            long,
            help = "delete the store first and read every transcript from its first line"
        )]
        rebuild: bool,
    },
    #[command(
        about = "read new transcript lines, then show the accounts as a website on this machine only"
    )]
    Serve {
        #[arg(
            value_name = "TRANSCRIPT_OR_FOLDER",
            help = "what to read before serving and on each refresh; ~/.claude/projects when left out"
        )]
        paths: Vec<PathBuf>,
        #[arg(long, value_name = "PORT", default_value_t = DEFAULT_SITE_PORT)]
        port: u16,
    },
}

fn main() -> ExitCode {
    let reeve = Reeve::parse();
    let outcome = match reeve.command {
        Command::Parse { paths, rebuild } => run_parse(reeve.store, paths, rebuild),
        Command::Serve { paths, port } => run_serve(reeve.store, paths, port),
    };
    match outcome {
        Ok(exit_code) => exit_code,
        Err(failure) => {
            eprintln!("reeve: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn run_parse(
    store_path: Option<PathBuf>,
    requested_paths: Vec<PathBuf>,
    rebuild: bool,
) -> Result<ExitCode, String> {
    let store_path = store_path_or_default(store_path)?;
    let transcript_paths = transcript_paths_or_default(requested_paths)?;
    if rebuild {
        Store::delete(&store_path)?;
    }
    let store = open_store(&store_path)?;
    let parse_run = read_new_transcript_lines(&store, &transcript_paths)?;
    print_to_standard_output(&parse_run.describe(&store, &store_path)?);
    Ok(if parse_run.files_that_failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn run_serve(
    store_path: Option<PathBuf>,
    requested_paths: Vec<PathBuf>,
    port: u16,
) -> Result<ExitCode, String> {
    let store_path = store_path_or_default(store_path)?;
    let transcript_paths = transcript_paths_or_default(requested_paths)?;
    let store = open_store(&store_path)?;
    let parse_run = read_new_transcript_lines(&store, &transcript_paths)?;
    print_to_standard_output(&format!("{}\n", parse_run.headline()));
    Site {
        store: &store,
        store_path: &store_path,
        transcript_paths: &transcript_paths,
        port,
    }
    .serve()?;
    Ok(ExitCode::SUCCESS)
}

fn open_store(store_path: &std::path::Path) -> Result<Store, String> {
    let opened = Store::open(store_path)?;
    if opened.was_emptied_for_a_new_schema {
        print_to_standard_output(
            "the store held an older layout, so it was emptied and every transcript is read from its first line\n",
        );
    }
    Ok(opened.store)
}

fn store_path_or_default(store_path: Option<PathBuf>) -> Result<PathBuf, String> {
    match store_path {
        Some(store_path) => Ok(store_path),
        None => path_under_home(STORE_FILE_UNDER_HOME),
    }
}

fn transcript_paths_or_default(requested_paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    if requested_paths.is_empty() {
        Ok(vec![path_under_home(TRANSCRIPTS_FOLDER_UNDER_HOME)?])
    } else {
        Ok(requested_paths)
    }
}

fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(path_under_home))
        .ok_or_else(|| "HOME is not set, so name the path".to_owned())
}

fn print_to_standard_output(text: &str) {
    let mut standard_output = std::io::stdout().lock();
    let _ = standard_output.write_all(text.as_bytes());
    let _ = standard_output.flush();
}
