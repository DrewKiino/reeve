mod accounts;
mod attribution;
mod board_citations;
mod board_code;
mod board_findings;
mod board_known;
mod board_server;
mod board_tools;
mod list_prices;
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

use crate::board_code::CodeRoots;
use crate::board_findings::{fill_board_from_final_reports, Board};
use crate::board_server::serve_board_tools;
use crate::board_tools::BoardTools;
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
    #[command(about = "a blackboard of what earlier agents found, for later agents to read from")]
    Board {
        #[command(subcommand)]
        board_command: BoardCommand,
    },
}

#[derive(Subcommand)]
enum BoardCommand {
    #[command(
        about = "fill a board from the final reports of a session's subagents, one finding for each part of a report that cites a file and line"
    )]
    Fill {
        #[arg(long, value_name = "SESSION_JSONL", help = "the session's transcript")]
        session: PathBuf,
        #[arg(
            long,
            value_name = "UTC_TIME",
            help = "take only subagents whose last line is earlier, written as transcripts write it, 2026-11-27T17:49:22.148Z"
        )]
        finished_before: String,
        #[arg(long, value_name = "FILE", help = "the board file to write")]
        board: PathBuf,
    },
    #[command(
        about = "serve the tools an agent reads code with, over MCP on standard input and output: search, outline, read, and findings when a board is named"
    )]
    Tools {
        #[arg(
            long = "root",
            value_name = "FOLDER",
            required = true,
            help = "a folder of code the tools may read; name it once for each folder"
        )]
        roots: Vec<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "a board file from board fill; without it there is no findings tool"
        )]
        board: Option<PathBuf>,
        #[arg(long, help = "print what was opened and stop, without serving")]
        describe: bool,
    },
}

fn main() -> ExitCode {
    let reeve = Reeve::parse();
    let outcome = match reeve.command {
        Command::Parse { paths, rebuild } => run_parse(reeve.store, paths, rebuild),
        Command::Serve { paths, port } => run_serve(reeve.store, paths, port),
        Command::Board { board_command } => match board_command {
            BoardCommand::Fill {
                session,
                finished_before,
                board,
            } => run_board_fill(&session, &finished_before, &board),
            BoardCommand::Tools {
                roots,
                board,
                describe,
            } => run_board_tools(&roots, board.as_deref(), describe),
        },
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

fn run_board_tools(
    roots: &[PathBuf],
    board_path: Option<&std::path::Path>,
    describe: bool,
) -> Result<ExitCode, String> {
    let board = board_path.map(Board::read_from).transpose()?;
    let board_tools = BoardTools::open(CodeRoots::open(roots)?, board);
    if describe {
        print_to_standard_output(&format!("{}\n", board_tools.describe_what_was_opened()));
        return Ok(ExitCode::SUCCESS);
    }
    serve_board_tools(&board_tools)?;
    Ok(ExitCode::SUCCESS)
}

fn run_board_fill(
    session_transcript: &std::path::Path,
    finished_before: &str,
    board_path: &std::path::Path,
) -> Result<ExitCode, String> {
    let board_fill = fill_board_from_final_reports(session_transcript, finished_before)?;
    board_fill.board.write_to(board_path)?;
    print_to_standard_output(&format!(
        "{} of {} subagents finished before {finished_before}, and {} of them handed back a final report\n{} findings citing {} places in files, and {} parts of reports left out for citing none\nboard written to {}\n",
        board_fill.subagents_that_finished_in_time,
        board_fill.subagents_in_the_session,
        board_fill.board.agents.len(),
        board_fill.board.findings.len(),
        board_fill.board.citation_count(),
        board_fill.report_items_without_a_citation,
        board_path.display(),
    ));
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
