use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use reeve::accounts::Accounts;
use reeve::chart_picture::save_tokens_per_agent_picture;
use reeve::claude_folders::{add_claude_folder, claude_folders, forget_claude_folder};
use reeve::database::{Database, OpenedDatabase};
use reeve::default_paths::default_database_path;
use reeve::farm::{
    ensure_default_folder_watched, farm_log, farm_status, milliseconds_since_1970, run_farm,
    start_farm, stop_farm,
};
use reeve::parse_run::{read_new_transcript_lines, rebuild_derived_tables};
use reeve::query::ask;
use reeve::serve::Site;
use reeve::verify::verify_raw_lines;
use reeve::write_lock::WriteLock;

const BYTES_PER_MEGABYTE: f64 = 1_048_576.0;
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
        alias = "store",
        global = true,
        value_name = "FILE",
        help = "the SQLite database file, ~/.reeve/reeve.sqlite when left out"
    )]
    database: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "keep reading transcripts as they are written, in the background")]
    Farm {
        #[command(subcommand)]
        command: FarmCommand,
    },
    #[command(
        about = "show whether the farm is on, the folders it watches and how far behind it is"
    )]
    Status,
    #[command(about = "run a read-only SQL query")]
    Query {
        #[arg(value_name = "SQL")]
        question: String,
        #[arg(long, help = "answer as a JSON array of rows")]
        json: bool,
    },
    #[command(about = "rebuild every transcript from the database and compare it with the file")]
    Check,
    #[command(
        about = "read transcripts into the database, each file from where the last parse of it stopped"
    )]
    Parse {
        #[arg(
            value_name = "TRANSCRIPT_OR_FOLDER",
            help = "a session's .jsonl, which brings its subagents, or a folder of them; every watched folder when left out"
        )]
        paths: Vec<PathBuf>,
        #[arg(
            long,
            help = "first rebuild every table from the stored transcript lines"
        )]
        rebuild: bool,
    },
    #[command(
        about = "read new transcript lines, then show the accounts as a website on this machine only"
    )]
    Serve {
        #[arg(
            value_name = "TRANSCRIPT_OR_FOLDER",
            help = "what to read before serving and on each refresh; every watched folder when left out"
        )]
        paths: Vec<PathBuf>,
        #[arg(long, value_name = "PORT", default_value_t = DEFAULT_SITE_PORT)]
        port: u16,
    },
    #[command(about = "read new transcript lines, then save a chart of the accounts as a PNG")]
    Export {
        #[arg(value_enum, help = "the chart to save")]
        chart: ExportedChart,
        #[arg(
            long,
            value_name = "FILE",
            help = "where to save the PNG; the chart's name in this folder when left out"
        )]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum FarmCommand {
    #[command(about = "turn the farm on, now and after every restart")]
    Start,
    #[command(about = "turn the farm off, and leave it off after a restart")]
    Stop,
    #[command(about = "watch another Claude folder, such as ~/.claude-2")]
    Add {
        #[arg(value_name = "FOLDER")]
        folder: PathBuf,
        #[arg(long, help = "what to call it; the folder's own name when left out")]
        name: Option<String>,
    },
    #[command(about = "stop watching a folder, and keep what was read from it")]
    Remove {
        #[arg(value_name = "NAME")]
        name: String,
    },
    #[command(hide = true)]
    Run,
}

#[derive(Clone, Copy, ValueEnum)]
enum ExportedChart {
    TokensPerAgent,
}

impl ExportedChart {
    fn picture_name(self) -> &'static str {
        match self {
            ExportedChart::TokensPerAgent => "tokens-per-agent.png",
        }
    }
}

fn main() -> ExitCode {
    let reeve = Reeve::parse();
    let outcome =
        database_path_or_default(reeve.database).and_then(|database_path| match reeve.command {
            Command::Farm { command } => run_farm_command(&database_path, command),
            Command::Status => run_status(&database_path),
            Command::Query { question, json } => ask(&database_path, &question).map(|answer| {
                print_to_standard_output(&if json {
                    answer.as_json()
                } else {
                    answer.as_lines()
                });
                ExitCode::SUCCESS
            }),
            Command::Check => run_check(&database_path),
            Command::Parse { paths, rebuild } => run_parse(&database_path, paths, rebuild),
            Command::Serve { paths, port } => run_serve(&database_path, paths, port),
            Command::Export { chart, out } => run_export(&database_path, chart, out),
        });
    match outcome {
        Ok(exit_code) => exit_code,
        Err(failure) => {
            eprintln!("reeve: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn run_parse(
    database_path: &Path,
    requested_paths: Vec<PathBuf>,
    rebuild: bool,
) -> Result<ExitCode, String> {
    let Some(_lock) = WriteLock::take(database_path)? else {
        print_to_standard_output("the farm is on and reads new lines by itself\n");
        return Ok(ExitCode::SUCCESS);
    };
    let opened = open_database(database_path)?;
    let database = opened.database;
    if rebuild || opened.needs_rebuild {
        let rebuild_run = rebuild_derived_tables(&database)?;
        print_to_standard_output(&format!(
            "rebuilt every table from the stored transcript lines: {}\n",
            rebuild_run.headline()
        ));
    }
    let transcript_paths = transcript_paths_or_watched_folders(&database, requested_paths)?;
    let parse_run = read_new_transcript_lines(&database, &transcript_paths)?;
    print_to_standard_output(&parse_run.describe(&database, database_path)?);
    Ok(if parse_run.files_that_failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn ingest_unless_farm_running(
    database_path: &Path,
    database: &Database,
    transcript_paths: &[PathBuf],
) -> Result<(), String> {
    let headline = match WriteLock::take(database_path)? {
        Some(_lock) => read_new_transcript_lines(database, transcript_paths)?.headline(),
        None => "the farm is on and reads new lines by itself".to_owned(),
    };
    print_to_standard_output(&format!("{headline}\n"));
    Ok(())
}

fn run_serve(
    database_path: &Path,
    requested_paths: Vec<PathBuf>,
    port: u16,
) -> Result<ExitCode, String> {
    let database = open_and_rebuild_if_needed(database_path)?;
    let transcript_paths = transcript_paths_or_watched_folders(&database, requested_paths)?;
    ingest_unless_farm_running(database_path, &database, &transcript_paths)?;
    Site {
        database: &database,
        database_path,
        transcript_paths: &transcript_paths,
        port,
    }
    .serve()?;
    Ok(ExitCode::SUCCESS)
}

fn run_export(
    database_path: &Path,
    chart: ExportedChart,
    picture_path: Option<PathBuf>,
) -> Result<ExitCode, String> {
    let database = open_and_rebuild_if_needed(database_path)?;
    let transcript_paths = transcript_paths_or_watched_folders(&database, Vec::new())?;
    ingest_unless_farm_running(database_path, &database, &transcript_paths)?;
    let picture_path = picture_path.unwrap_or_else(|| PathBuf::from(chart.picture_name()));
    let agent_runs = Accounts::open(database_path)?.agent_runs()?;
    match chart {
        ExportedChart::TokensPerAgent => save_tokens_per_agent_picture(&agent_runs, &picture_path)?,
    }
    print_to_standard_output(&format!("saved {}\n", picture_path.display()));
    Ok(ExitCode::SUCCESS)
}

fn run_farm_command(database_path: &Path, command: FarmCommand) -> Result<ExitCode, String> {
    match command {
        FarmCommand::Start => {
            start_farm(database_path)?;
            print_to_standard_output("the farm is on, and starts again after a restart\n");
        }
        FarmCommand::Stop => {
            stop_farm(database_path)?;
            print_to_standard_output("the farm is off, and stays off after a restart\n");
        }
        FarmCommand::Add { folder, name } => {
            let database = open_database(database_path)?.database;
            ensure_default_folder_watched(&database)?;
            let added = add_claude_folder(&database, &folder, name.as_deref())?;
            print_to_standard_output(&format!(
                "{} is watched as {}\n",
                added.transcripts_folder.display(),
                added.name
            ));
        }
        FarmCommand::Remove { name } => {
            forget_claude_folder(&open_database(database_path)?.database, &name)?;
            print_to_standard_output(&format!(
                "{name} is no longer watched, and what was read from it stays\n"
            ));
        }
        FarmCommand::Run => run_farm(database_path)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn run_status(database_path: &Path) -> Result<ExitCode, String> {
    let status = farm_status(database_path)?;
    let mut lines = match (status.is_installed, status.is_running) {
        (true, true) => "farm: on\n".to_owned(),
        (true, false) => format!(
            "farm: on, but not running; see {}\n",
            farm_log(database_path).display()
        ),
        (false, true) => "farm: off, but another reeve is reading now\n".to_owned(),
        (false, false) => "farm: off\n".to_owned(),
    };
    if let Some(last_poll_ms) = status.last_poll_ms {
        let seconds_ago = milliseconds_since_1970().saturating_sub(last_poll_ms) / 1000;
        let _ = writeln!(lines, "last poll: {seconds_ago} s ago");
    }
    let _ = writeln!(lines, "database: {}", database_path.display());
    for folder in &status.folders {
        let _ = writeln!(
            lines,
            "{}: {} transcripts, {:.1} MB not read yet, {}",
            folder.name,
            folder.transcript_files,
            folder.bytes_not_read_yet as f64 / BYTES_PER_MEGABYTE,
            folder.transcripts_folder.display()
        );
    }
    print_to_standard_output(&lines);
    Ok(ExitCode::SUCCESS)
}

fn run_check(database_path: &Path) -> Result<ExitCode, String> {
    let check = verify_raw_lines(&open_database(database_path)?.database)?;
    let mut lines = format!(
        "{} transcripts compared with the database\n{} lines are the same, {} of them after a secret was removed\n{} lines differ\n",
        check.transcripts_compared,
        check.lines_the_same,
        check.lines_with_a_secret_removed,
        check.lines_that_differ
    );
    if check.transcripts_no_longer_on_disk > 0 {
        let _ = writeln!(
            lines,
            "{} transcripts are only in the database now",
            check.transcripts_no_longer_on_disk
        );
    }
    for difference in &check.first_differences {
        let _ = writeln!(lines, "  {difference}");
    }
    print_to_standard_output(&lines);
    Ok(if check.lines_that_differ == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn open_database(database_path: &Path) -> Result<OpenedDatabase, String> {
    let opened = Database::open(database_path)?;
    if let Some(backup) = &opened.backup_path {
        print_to_standard_output(&format!(
            "the database had an older schema version, so it was backed up as {}\n",
            backup.display()
        ));
    }
    Ok(opened)
}

fn open_and_rebuild_if_needed(database_path: &Path) -> Result<Database, String> {
    let opened = open_database(database_path)?;
    if opened.needs_rebuild {
        let _lock = WriteLock::take(database_path)?.ok_or(
            "another reeve is rebuilding this database's tables; try again in a few minutes",
        )?;
        rebuild_derived_tables(&opened.database)?;
    }
    Ok(opened.database)
}

fn database_path_or_default(database_path: Option<PathBuf>) -> Result<PathBuf, String> {
    match database_path {
        Some(database_path) => Ok(database_path),
        None => default_database_path(),
    }
}

fn transcript_paths_or_watched_folders(
    database: &Database,
    requested_paths: Vec<PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    if !requested_paths.is_empty() {
        return Ok(requested_paths);
    }
    ensure_default_folder_watched(database)?;
    Ok(claude_folders(database)?
        .into_iter()
        .map(|folder| folder.transcripts_folder)
        .filter(|folder| folder.is_dir())
        .collect())
}

fn print_to_standard_output(text: &str) {
    let mut standard_output = std::io::stdout().lock();
    let _ = standard_output.write_all(text.as_bytes());
    let _ = standard_output.flush();
}
