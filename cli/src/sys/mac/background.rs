use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use super::home_folder;

const LAUNCH_AGENTS_FOLDER_UNDER_HOME: &str = "Library/LaunchAgents";
const TIMES_TO_TRY_LOADING: u32 = 10;
const TIME_BETWEEN_TRIES: Duration = Duration::from_millis(500);

pub struct BackgroundJob {
    pub name: String,
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub log_path: PathBuf,
    pub stop_request_path: PathBuf,
}

pub fn run_from_now_on(job: &BackgroundJob) -> Result<(), String> {
    let plist_path = plist_path(job)?;
    if let Some(folder) = plist_path.parent() {
        fs::create_dir_all(folder)
            .map_err(|error| format!("{} cannot be created: {error}", folder.display()))?;
    }
    fs::write(&plist_path, plist(job))
        .map_err(|error| format!("{} cannot be written: {error}", plist_path.display()))?;
    let domain = domain_of_this_user()?;
    let _ = launchctl(&["bootout", &format!("{domain}/{}", job.name)]);
    let mut last_failure = String::new();
    for _ in 0..TIMES_TO_TRY_LOADING {
        match launchctl(&["bootstrap", &domain, &plist_path.display().to_string()]) {
            Ok(()) => return Ok(()),
            Err(failure) => last_failure = failure,
        }
        thread::sleep(TIME_BETWEEN_TRIES);
    }
    let _ = fs::remove_file(&plist_path);
    Err(last_failure)
}

pub fn stop_running(job: &BackgroundJob) -> Result<(), String> {
    let plist_path = plist_path(job)?;
    let was_set_to_run = plist_path.exists();
    if was_set_to_run {
        fs::remove_file(&plist_path)
            .map_err(|error| format!("{} cannot be removed: {error}", plist_path.display()))?;
    }
    let service = format!("{}/{}", domain_of_this_user()?, job.name);
    if launchctl(&["print", &service]).is_err() {
        return Ok(());
    }
    launchctl(&["bootout", &service])
}

pub fn is_set_to_run(job: &BackgroundJob) -> bool {
    plist_path(job).is_ok_and(|plist_path| plist_path.exists())
}

fn plist_path(job: &BackgroundJob) -> Result<PathBuf, String> {
    home_folder()
        .map(|home| {
            home.join(LAUNCH_AGENTS_FOLDER_UNDER_HOME)
                .join(format!("{}.plist", job.name))
        })
        .ok_or_else(|| "HOME is not set, so reeve cannot start by itself".to_owned())
}

fn plist(job: &BackgroundJob) -> String {
    let program_and_arguments: String = std::iter::once(job.program.display().to_string())
        .chain(job.arguments.iter().cloned())
        .map(|word| format!("    <string>{}</string>\n", in_xml(&word)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{name}</string>
  <key>ProgramArguments</key>
  <array>
{program_and_arguments}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ProcessType</key>
  <string>Background</string>
  <key>StandardErrorPath</key>
  <string>{log_path}</string>
</dict>
</plist>
"#,
        name = in_xml(&job.name),
        log_path = in_xml(&job.log_path.display().to_string()),
    )
}

fn in_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn domain_of_this_user() -> Result<String, String> {
    let output = Command::new("id")
        .arg("-u")
        .output()
        .map_err(|error| format!("this user's id cannot be read: {error}"))?;
    Ok(format!(
        "gui/{}",
        String::from_utf8_lossy(&output.stdout).trim()
    ))
}

fn launchctl(arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("launchctl")
        .args(arguments)
        .output()
        .map_err(|error| format!("launchctl cannot be run: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "launchctl {} failed: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}
