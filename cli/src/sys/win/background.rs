use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const KEY_OF_PROGRAMS_STARTED_AT_SIGN_IN: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct BackgroundJob {
    pub name: String,
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub log_path: PathBuf,
    pub stop_request_path: PathBuf,
}

pub fn install_and_start(job: &BackgroundJob) -> Result<(), String> {
    let _ = fs::remove_file(&job.stop_request_path);
    let command_line: Vec<String> = std::iter::once(job.program.display().to_string())
        .chain(job.arguments.iter().cloned())
        .map(|word| format!("\"{word}\""))
        .collect();
    reg(&[
        "add",
        KEY_OF_PROGRAMS_STARTED_AT_SIGN_IN,
        "/v",
        &job.name,
        "/t",
        "REG_SZ",
        "/d",
        &command_line.join(" "),
        "/f",
    ])?;
    let log = fs::File::create(&job.log_path)
        .map_err(|error| format!("{} cannot be written: {error}", job.log_path.display()))?;
    Command::new(&job.program)
        .args(&job.arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("reeve cannot start in the background: {error}"))
}

pub fn stop_and_uninstall(job: &BackgroundJob) -> Result<(), String> {
    if is_installed(job) {
        reg(&[
            "delete",
            KEY_OF_PROGRAMS_STARTED_AT_SIGN_IN,
            "/v",
            &job.name,
            "/f",
        ])?;
    }
    fs::write(&job.stop_request_path, b"").map_err(|error| {
        format!(
            "{} cannot be written: {error}",
            job.stop_request_path.display()
        )
    })
}

pub fn is_installed(job: &BackgroundJob) -> bool {
    reg(&["query", KEY_OF_PROGRAMS_STARTED_AT_SIGN_IN, "/v", &job.name]).is_ok()
}

fn reg(arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("reg")
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("reg cannot be run: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "reg {} failed: {}",
        arguments.first().copied().unwrap_or_default(),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}
