use crate::sys::{in_one_spelling, last_path_part, parts_below_the_root, program_named_by};

const WORDS_BEFORE_A_PROGRAM: [&str; 9] = [
    "do", "then", "else", "elif", "if", "while", "until", "!", "{",
];
const PROGRAMS_THAT_RUN_ANOTHER_PROGRAM: [&str; 8] = [
    "sudo", "env", "nohup", "exec", "command", "time", "nice", "timeout",
];
const PROGRAM_THAT_TAKES_A_DURATION_FIRST: &str = "timeout";
const WORD_THAT_DEFINES_A_FUNCTION: &str = "function";
const WORDS_THAT_DECLARE_VARIABLES: [&str; 5] =
    ["export", "local", "declare", "typeset", "readonly"];
const MOST_VARIABLES_FOLLOWED_TO_A_PROGRAM: usize = 4;
const SUBSTITUTION_PLACEHOLDER_START: &str = "$(";
const SUBSTITUTION_PLACEHOLDER_REST: &[u8] = b"(...)";
const HOME_DIRECTORY_VARIABLE: &str = "HOME";
const HOME_DIRECTORY_SHORTHAND: &str = "~";
const PROGRAM_THAT_CHANGES_DIRECTORY: &str = "cd";
const PROGRAM_THAT_CHANGES_TICKETS: &str = "gh";
const FLAGS_THAT_NAME_A_REPOSITORY: [&str; 2] = ["-R", "--repo"];
const DEVICE_FOLDER: &str = "/dev/";
const PROGRAM_THAT_SHOWS_A_FILE_AT_A_REVISION: (&str, &str) = ("git", "show");
const PROGRAMS_THAT_CHANGE_THE_FILES_THEY_NAME: [&str; 3] = ["tee", "rm", "touch"];
const PROGRAMS_THAT_CHANGE_THEIR_LAST_ARGUMENT: [&str; 2] = ["cp", "mv"];

struct ProgramThatReadsFiles {
    program: &'static str,
    first_argument_is_a_script: bool,
    flags_that_give_the_script: &'static [&'static str],
    flags_that_take_a_value: &'static [&'static str],
    names_folders_too: bool,
    flag_start_that_changes_the_file: Option<&'static str>,
}

const FLAGS_OF_A_SEARCH_THAT_TAKE_A_VALUE: &[&str] = &[
    "-e",
    "-f",
    "-A",
    "-B",
    "-C",
    "-m",
    "-g",
    "-t",
    "-T",
    "--include",
    "--exclude",
    "--exclude-dir",
    "--glob",
    "--type",
];

const fn program_that_prints_files(
    program: &'static str,
    flags_that_take_a_value: &'static [&'static str],
) -> ProgramThatReadsFiles {
    ProgramThatReadsFiles {
        program,
        first_argument_is_a_script: false,
        flags_that_give_the_script: &[],
        flags_that_take_a_value,
        names_folders_too: false,
        flag_start_that_changes_the_file: None,
    }
}

const fn program_that_searches_files(program: &'static str) -> ProgramThatReadsFiles {
    ProgramThatReadsFiles {
        program,
        first_argument_is_a_script: true,
        flags_that_give_the_script: &["-e", "-f"],
        flags_that_take_a_value: FLAGS_OF_A_SEARCH_THAT_TAKE_A_VALUE,
        names_folders_too: true,
        flag_start_that_changes_the_file: None,
    }
}

const PROGRAMS_THAT_READ_FILES: [ProgramThatReadsFiles; 11] = [
    program_that_prints_files("cat", &[]),
    program_that_prints_files("head", &["-n", "-c"]),
    program_that_prints_files("tail", &["-n", "-c"]),
    program_that_prints_files("wc", &[]),
    program_that_prints_files("nl", &[]),
    program_that_searches_files("grep"),
    program_that_searches_files("egrep"),
    program_that_searches_files("fgrep"),
    program_that_searches_files("rg"),
    ProgramThatReadsFiles {
        program: "sed",
        first_argument_is_a_script: true,
        flags_that_give_the_script: &["-e", "-f"],
        flags_that_take_a_value: &["-e", "-f"],
        names_folders_too: false,
        flag_start_that_changes_the_file: Some("-i"),
    },
    ProgramThatReadsFiles {
        program: "awk",
        first_argument_is_a_script: true,
        flags_that_give_the_script: &["-f"],
        flags_that_take_a_value: &["-f", "-F", "-v"],
        names_folders_too: false,
        flag_start_that_changes_the_file: None,
    },
];
const SHELL_WORDS_THAT_RUN_NO_PROGRAM: [&str; 34] = [
    "cd", "pushd", "popd", "export", "unset", "set", "source", ".", "true", "false", ":", "local",
    "declare", "typeset", "shopt", "trap", "wait", "alias", "for", "done", "fi", "esac", "case",
    "}", "function", "select", "return", "exit", "break", "continue", "read", "[", "[[", "test",
];
const INTERPRETERS: [&str; 11] = [
    "python",
    "python3",
    "node",
    "bash",
    "sh",
    "zsh",
    "ruby",
    "perl",
    "deno",
    "bun",
    "osascript",
];
const INTERPRETER_FLAGS_FOR_INLINE_CODE: [&str; 2] = ["-c", "-e"];
const INTERPRETER_FLAG_FOR_A_MODULE: &str = "-m";
const INTERPRETER_ARGUMENT_FOR_A_SCRIPT_ON_STANDARD_INPUT: &str = "-";

struct ProgramWithSubcommands {
    program: &'static str,
    flags_that_take_a_value: &'static [&'static str],
    subcommand_words: usize,
}

const PROGRAMS_WITH_SUBCOMMANDS: [ProgramWithSubcommands; 22] = [
    ProgramWithSubcommands {
        program: "git",
        flags_that_take_a_value: &["-C", "-c", "--git-dir", "--work-tree"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "cargo",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "make",
        flags_that_take_a_value: &["-C", "-f", "-j"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "quiver",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "arrow",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "reeve",
        flags_that_take_a_value: &["--database"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "kache",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "kiln_lab",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "gh",
        flags_that_take_a_value: &["-R", "--repo"],
        subcommand_words: 2,
    },
    ProgramWithSubcommands {
        program: "npm",
        flags_that_take_a_value: &["--prefix"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "pnpm",
        flags_that_take_a_value: &["-C", "--filter"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "yarn",
        flags_that_take_a_value: &["--cwd"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "npx",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "docker",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "brew",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "railway",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "rustup",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "xcrun",
        flags_that_take_a_value: &["--sdk"],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "launchctl",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "aws",
        flags_that_take_a_value: &["--profile", "--region"],
        subcommand_words: 2,
    },
    ProgramWithSubcommands {
        program: "claude",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
    ProgramWithSubcommands {
        program: "umbr",
        flags_that_take_a_value: &[],
        subcommand_words: 1,
    },
];

#[derive(PartialEq, Eq)]
pub struct ProgramRun {
    pub program: String,
    pub subcommand: Option<String>,
}

#[derive(PartialEq, Eq)]
pub struct FileTouched {
    pub path: String,
    pub was_changed: bool,
}

pub struct TicketCommand {
    pub action: String,
    pub repository: Option<String>,
    pub ticket_number: Option<i64>,
}

#[derive(Default)]
pub struct ShellCommandReading {
    pub program_runs: Vec<ProgramRun>,
    pub ticket_commands: Vec<TicketCommand>,
    pub files_touched: Vec<FileTouched>,
}

impl ShellCommandReading {
    fn note_file(&mut self, path: Option<String>, was_changed: bool) {
        let Some(path) = path else {
            return;
        };
        let file_touched = FileTouched { path, was_changed };
        if !self.files_touched.contains(&file_touched) {
            self.files_touched.push(file_touched);
        }
    }
}

pub fn read_shell_command(
    shell_command: &str,
    working_directory: Option<&str>,
    home_directory: Option<&str>,
) -> ShellCommandReading {
    let mut names_defined = NamesTheCommandDefines::default();
    if let Some(home_directory) = home_directory {
        names_defined.variables.push((
            HOME_DIRECTORY_VARIABLE.to_owned(),
            home_directory.to_owned(),
        ));
    }
    let mut directory = working_directory.map(str::to_owned);
    let mut reading = ShellCommandReading::default();
    for simple_command in ShellReader::read(shell_command) {
        let words = &simple_command.words;
        for file_written in files_written_by_redirects(words) {
            let path = names_defined.absolute_path(file_written, directory.as_deref());
            reading.note_file(path, true);
        }
        if let Some(directory_changed_to) = directory_changed_to(words) {
            directory = names_defined.absolute_path(directory_changed_to, directory.as_deref());
            continue;
        }
        let Some(program_started) = names_defined.program_started_by(words, 0) else {
            continue;
        };
        for file_named in files_named_in_the_arguments(&program_started) {
            let path = names_defined.absolute_path(file_named.word, directory.as_deref());
            reading.note_file(path, file_named.is_changed);
        }
        if let Some(ticket_command) = names_defined.ticket_command_in(&program_started) {
            reading.ticket_commands.push(ticket_command);
        }
        let program_run = ProgramRun {
            program: program_started.program,
            subcommand: program_started.subcommand,
        };
        if !simple_command.reads_a_pipe && !reading.program_runs.contains(&program_run) {
            reading.program_runs.push(program_run);
        }
    }
    reading
}

struct ProgramStarted {
    program: String,
    subcommand: Option<String>,
    arguments: Vec<String>,
}

struct FileNamed<'argument> {
    word: &'argument str,
    is_changed: bool,
}

fn directory_changed_to(words: &[String]) -> Option<&str> {
    let (first_word, arguments) = words.split_first()?;
    if first_word != PROGRAM_THAT_CHANGES_DIRECTORY {
        return None;
    }
    Some(
        arguments
            .iter()
            .map(String::as_str)
            .find(|argument| !argument.starts_with('-'))
            .unwrap_or(HOME_DIRECTORY_SHORTHAND),
    )
}

fn files_written_by_redirects(words: &[String]) -> Vec<&str> {
    let mut files_written: Vec<&str> = Vec::new();
    for (word_position, word) in words.iter().enumerate() {
        let after_the_file_descriptor = word
            .trim_start_matches(|character: char| character.is_ascii_digit() || character == '&');
        if !after_the_file_descriptor.starts_with('>') {
            continue;
        }
        let written_in_the_word = after_the_file_descriptor.trim_start_matches(['>', '|']);
        if written_in_the_word.starts_with('&') {
            continue;
        }
        let file_written = if written_in_the_word.is_empty() {
            words.get(word_position + 1).map(String::as_str)
        } else {
            Some(written_in_the_word)
        };
        if let Some(file_written) =
            file_written.filter(|file_written| !file_written.starts_with(DEVICE_FOLDER))
        {
            files_written.push(file_written);
        }
    }
    files_written
}

fn arguments_that_are_not_redirects(arguments: &[String]) -> Vec<&str> {
    let mut kept_arguments: Vec<&str> = Vec::new();
    let mut arguments = arguments.iter().map(String::as_str);
    while let Some(argument) = arguments.next() {
        match target_written_in_a_redirect(argument) {
            Some("") => {
                arguments.next();
            }
            Some(_) => {}
            None => kept_arguments.push(argument),
        }
    }
    kept_arguments
}

fn files_named_in_the_arguments(program_started: &ProgramStarted) -> Vec<FileNamed<'_>> {
    let program = program_started.program.as_str();
    let arguments = arguments_that_are_not_redirects(&program_started.arguments);
    if program == PROGRAM_THAT_SHOWS_A_FILE_AT_A_REVISION.0
        && program_started.subcommand.as_deref() == Some(PROGRAM_THAT_SHOWS_A_FILE_AT_A_REVISION.1)
    {
        return arguments
            .iter()
            .filter(|argument| !argument.starts_with('-'))
            .filter_map(|argument| argument.split_once(':'))
            .map(|(_, path_in_the_repository)| FileNamed {
                word: path_in_the_repository,
                is_changed: false,
            })
            .collect();
    }
    if PROGRAMS_THAT_CHANGE_THE_FILES_THEY_NAME.contains(&program) {
        return words_that_are_not_flags(&arguments)
            .map(|word| FileNamed {
                word,
                is_changed: true,
            })
            .collect();
    }
    if PROGRAMS_THAT_CHANGE_THEIR_LAST_ARGUMENT.contains(&program) {
        return words_that_are_not_flags(&arguments)
            .last()
            .map(|word| FileNamed {
                word,
                is_changed: true,
            })
            .into_iter()
            .collect();
    }
    let Some(reading_program) = PROGRAMS_THAT_READ_FILES
        .iter()
        .find(|reading_program| reading_program.program == program)
    else {
        return Vec::new();
    };
    let is_changed = reading_program
        .flag_start_that_changes_the_file
        .is_some_and(|flag_start| {
            arguments
                .iter()
                .any(|argument| argument.starts_with(flag_start))
        });
    let script_is_given_by_a_flag = arguments.iter().any(|argument| {
        reading_program
            .flags_that_give_the_script
            .contains(argument)
    });
    let mut script_is_still_to_come =
        reading_program.first_argument_is_a_script && !script_is_given_by_a_flag;
    let mut files_named: Vec<FileNamed> = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if reading_program.flags_that_take_a_value.contains(&argument) {
            arguments.next();
            continue;
        }
        if argument.is_empty() || argument.starts_with('-') || argument.starts_with('+') {
            continue;
        }
        if script_is_still_to_come {
            script_is_still_to_come = false;
            continue;
        }
        if reading_program.names_folders_too && !looks_like_a_file_name(argument) {
            continue;
        }
        files_named.push(FileNamed {
            word: argument,
            is_changed,
        });
    }
    files_named
}

fn words_that_are_not_flags<'arguments, 'argument>(
    arguments: &'arguments [&'argument str],
) -> impl Iterator<Item = &'argument str> + use<'arguments, 'argument> {
    arguments
        .iter()
        .copied()
        .filter(|argument| !argument.is_empty() && !argument.starts_with('-'))
}

fn looks_like_a_file_name(path: &str) -> bool {
    last_path_part(path)
        .char_indices()
        .any(|(character_position, character)| character == '.' && character_position > 0)
}

fn names_one_file(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['$', '*', '?', '[', ']', '{', '}', '`', '\n'])
        && !path.chars().all(|character| character.is_ascii_digit())
}

fn without_dot_parts(root: &str, parts: &str) -> String {
    let mut stored_parts: Vec<&str> = Vec::new();
    for part in parts.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stored_parts.pop();
            }
            _ => stored_parts.push(part),
        }
    }
    format!("{root}/{}", stored_parts.join("/"))
}

#[derive(Default)]
struct NamesTheCommandDefines {
    functions: Vec<String>,
    variables: Vec<(String, String)>,
}

impl NamesTheCommandDefines {
    fn absolute_path(&self, word: &str, directory: Option<&str>) -> Option<String> {
        let mut path = word.to_owned();
        for _ in 0..MOST_VARIABLES_FOLLOWED_TO_A_PROGRAM {
            let with_variables_filled_in = self.with_variables_filled_in(&path);
            if with_variables_filled_in == path {
                break;
            }
            path = with_variables_filled_in;
        }
        if let Some(below_home) = path.strip_prefix(HOME_DIRECTORY_SHORTHAND) {
            if below_home.is_empty() || below_home.starts_with('/') {
                path = format!("{}{below_home}", self.value_of(HOME_DIRECTORY_VARIABLE)?);
            }
        }
        if !names_one_file(&path) {
            return None;
        }
        let path = in_one_spelling(&path);
        if let Some((root, parts)) = parts_below_the_root(&path) {
            return Some(without_dot_parts(root, parts));
        }
        let below_the_directory = format!("{}/{path}", directory?);
        let (root, parts) =
            parts_below_the_root(&below_the_directory).unwrap_or(("", &below_the_directory));
        Some(without_dot_parts(root, parts))
    }

    fn value_of(&self, variable_name: &str) -> Option<&str> {
        self.variables
            .iter()
            .rev()
            .find(|(name, _)| name == variable_name)
            .map(|(_, value)| value.as_str())
            .filter(|value| {
                !value.trim().is_empty() && !value.starts_with(SUBSTITUTION_PLACEHOLDER_START)
            })
    }

    fn with_variables_filled_in(&self, word: &str) -> String {
        let mut filled_in = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(dollar_position) = rest.find('$') {
            filled_in.push_str(&rest[..dollar_position]);
            let after_the_dollar = &rest[dollar_position + 1..];
            let is_in_braces = after_the_dollar.starts_with('{');
            let name_start = usize::from(is_in_braces);
            let name_length = after_the_dollar[name_start..]
                .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
                .unwrap_or(after_the_dollar.len() - name_start);
            let variable_name = &after_the_dollar[name_start..name_start + name_length];
            let name_end = name_start + name_length;
            let closes_its_braces = !is_in_braces || after_the_dollar[name_end..].starts_with('}');
            match self
                .value_of(variable_name)
                .filter(|_| closes_its_braces && !variable_name.is_empty())
            {
                Some(variable_value) => {
                    filled_in.push_str(variable_value);
                    rest = &after_the_dollar[name_end + usize::from(is_in_braces)..];
                }
                None => {
                    filled_in.push('$');
                    rest = after_the_dollar;
                }
            }
        }
        filled_in.push_str(rest);
        filled_in
    }

    fn program_started_by(
        &mut self,
        words: &[String],
        variables_followed: usize,
    ) -> Option<ProgramStarted> {
        let first_word = words.first()?.as_str();
        if first_word == WORD_THAT_DEFINES_A_FUNCTION {
            if let Some(function_name) = words.get(1) {
                self.functions
                    .push(function_name.trim_end_matches("()").to_owned());
            }
            return None;
        }
        let declares_variables = WORDS_THAT_DECLARE_VARIABLES.contains(&first_word);
        if declares_variables || words.iter().all(|word| sets_a_variable(word)) {
            self.variables.extend(
                words
                    .iter()
                    .filter(|word| sets_a_variable(word))
                    .filter_map(|word| word.split_once('='))
                    .map(|(name, value)| (name.to_owned(), value.to_owned())),
            );
            return None;
        }
        let mut remaining_words = words;
        loop {
            let first_word = remaining_words.first()?.as_str();
            if WORDS_BEFORE_A_PROGRAM.contains(&first_word) || sets_a_variable(first_word) {
                remaining_words = &remaining_words[1..];
                continue;
            }
            if let Some(redirect_target) = target_written_in_a_redirect(first_word) {
                let target_is_the_next_word = redirect_target.is_empty();
                remaining_words = &remaining_words[1..];
                if target_is_the_next_word && !remaining_words.is_empty() {
                    remaining_words = &remaining_words[1..];
                }
                continue;
            }
            if !PROGRAMS_THAT_RUN_ANOTHER_PROGRAM.contains(&program_named_by(first_word)) {
                break;
            }
            let takes_a_duration_first =
                program_named_by(first_word) == PROGRAM_THAT_TAKES_A_DURATION_FIRST;
            remaining_words = &remaining_words[1..];
            while remaining_words
                .first()
                .is_some_and(|word| word.starts_with('-') || sets_a_variable(word))
            {
                remaining_words = &remaining_words[1..];
            }
            if takes_a_duration_first && !remaining_words.is_empty() {
                remaining_words = &remaining_words[1..];
            }
        }
        let (program_word, arguments) = remaining_words.split_first()?;
        if SHELL_WORDS_THAT_RUN_NO_PROGRAM.contains(&program_word.as_str())
            || self.functions.contains(program_word)
        {
            return None;
        }
        if variables_followed < MOST_VARIABLES_FOLLOWED_TO_A_PROGRAM {
            if let Some(variable_value) = self.value_of_a_variable_standing_alone(program_word) {
                let mut words_with_the_value: Vec<String> = variable_value
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                words_with_the_value.extend_from_slice(arguments);
                return self.program_started_by(&words_with_the_value, variables_followed + 1);
            }
        }
        let program = program_named_by(program_word);
        if program.is_empty() {
            return None;
        }
        Some(ProgramStarted {
            program: program.to_owned(),
            subcommand: subcommand_of(program, arguments),
            arguments: arguments.to_vec(),
        })
    }

    fn ticket_command_in(&self, program_started: &ProgramStarted) -> Option<TicketCommand> {
        if program_started.program != PROGRAM_THAT_CHANGES_TICKETS {
            return None;
        }
        let (subject, action) = program_started.subcommand.as_deref()?.split_once(' ')?;
        let action = match subject {
            "issue" => action.to_owned(),
            "project" => format!("board {action}"),
            _ => return None,
        };
        let arguments: Vec<String> = program_started
            .arguments
            .iter()
            .map(|argument| self.with_variables_filled_in(argument))
            .collect();
        let repository = arguments
            .iter()
            .zip(arguments.iter().skip(1))
            .find(|(flag, _)| FLAGS_THAT_NAME_A_REPOSITORY.contains(&flag.as_str()))
            .map(|(_, repository)| repository.clone())
            .or_else(|| {
                arguments
                    .iter()
                    .find_map(|argument| argument.strip_prefix("--repo=").map(str::to_owned))
            });
        let ticket_word = arguments
            .iter()
            .skip_while(|argument| **argument != "issue")
            .nth(2)
            .filter(|_| subject == "issue");
        let ticket_number = ticket_word.and_then(|word| {
            word.rsplit('/')
                .next()
                .and_then(|last| last.trim_start_matches('#').parse().ok())
        });
        let repository_in_a_link = ticket_word
            .and_then(|word| word.strip_prefix("https://github.com/"))
            .and_then(|link| link.split_once("/issues/"))
            .map(|(repository, _)| repository.to_owned());
        Some(TicketCommand {
            action,
            repository: repository.or(repository_in_a_link),
            ticket_number,
        })
    }

    fn value_of_a_variable_standing_alone(&self, word: &str) -> Option<String> {
        let variable_name = word
            .strip_prefix('$')?
            .trim_start_matches('{')
            .trim_end_matches('}');
        self.value_of(variable_name).map(str::to_owned)
    }
}

fn subcommand_of(program: &str, arguments: &[String]) -> Option<String> {
    if INTERPRETERS.contains(&program) {
        return what_an_interpreter_runs(arguments);
    }
    let known_program = PROGRAMS_WITH_SUBCOMMANDS
        .iter()
        .find(|known_program| known_program.program == program)?;
    let mut subcommand_words: Vec<&str> = Vec::new();
    let mut arguments = arguments.iter().map(String::as_str);
    while let Some(argument) = arguments.next() {
        if known_program.flags_that_take_a_value.contains(&argument) {
            arguments.next();
            continue;
        }
        if argument.starts_with('-') || argument.starts_with('+') || sets_a_variable(argument) {
            continue;
        }
        if !is_a_plain_word(argument) {
            break;
        }
        subcommand_words.push(argument);
        if subcommand_words.len() == known_program.subcommand_words {
            break;
        }
    }
    if subcommand_words.is_empty() {
        return None;
    }
    Some(subcommand_words.join(" "))
}

fn what_an_interpreter_runs(arguments: &[String]) -> Option<String> {
    let mut arguments = arguments.iter().map(String::as_str);
    while let Some(argument) = arguments.next() {
        if INTERPRETER_FLAGS_FOR_INLINE_CODE.contains(&argument) {
            return Some(argument.to_owned());
        }
        if argument == INTERPRETER_FLAG_FOR_A_MODULE {
            let module = arguments.next().filter(|module| is_a_plain_word(module))?;
            return Some(format!("{INTERPRETER_FLAG_FOR_A_MODULE} {module}"));
        }
        if argument == INTERPRETER_ARGUMENT_FOR_A_SCRIPT_ON_STANDARD_INPUT {
            return None;
        }
        if argument.starts_with('-') {
            continue;
        }
        let script = last_path_part(argument);
        return is_a_plain_word(script).then(|| script.to_owned());
    }
    None
}

fn target_written_in_a_redirect(word: &str) -> Option<&str> {
    let after_the_file_descriptor =
        word.trim_start_matches(|character: char| character.is_ascii_digit() || character == '&');
    after_the_file_descriptor
        .starts_with(['<', '>'])
        .then(|| after_the_file_descriptor.trim_start_matches(['<', '>', '&', '|']))
}

fn sets_a_variable(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut name_characters = name.chars();
    name_characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name_characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn is_a_plain_word(word: &str) -> bool {
    !word.is_empty()
        && word.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ':')
        })
}

struct SimpleCommand {
    words: Vec<String>,
    reads_a_pipe: bool,
}

struct ShellReader<'command> {
    bytes: &'command [u8],
    position: usize,
    simple_commands: Vec<SimpleCommand>,
    words: Vec<String>,
    word: Vec<u8>,
    word_is_open: bool,
    reads_a_pipe: bool,
    here_document_ends: Vec<Vec<u8>>,
}

impl<'command> ShellReader<'command> {
    fn read(shell_command: &'command str) -> Vec<SimpleCommand> {
        let mut reader = ShellReader {
            bytes: shell_command.as_bytes(),
            position: 0,
            simple_commands: Vec::new(),
            words: Vec::new(),
            word: Vec::new(),
            word_is_open: false,
            reads_a_pipe: false,
            here_document_ends: Vec::new(),
        };
        while let Some(byte) = reader.byte_at(0) {
            reader.read_from(byte);
        }
        reader.end_simple_command(false);
        reader.simple_commands
    }

    fn byte_at(&self, bytes_ahead: usize) -> Option<u8> {
        self.bytes.get(self.position + bytes_ahead).copied()
    }

    fn read_from(&mut self, byte: u8) {
        let next_byte = self.byte_at(1);
        match byte {
            b'\\' => {
                if let Some(escaped_byte) = next_byte.filter(|escaped_byte| *escaped_byte != b'\n')
                {
                    self.add_to_word(escaped_byte);
                }
                self.position += 2;
            }
            b'\'' => {
                self.position += 1;
                self.word_is_open = true;
                while let Some(quoted_byte) = self.byte_at(0) {
                    self.position += 1;
                    if quoted_byte == b'\'' {
                        break;
                    }
                    self.word.push(quoted_byte);
                }
            }
            b'"' => self.read_double_quoted(),
            b'$' | b'<' | b'>' if next_byte == Some(b'(') => {
                self.add_to_word(byte);
                self.position += 1;
                self.skip_substitution();
                if byte == b'$' {
                    self.word.extend_from_slice(SUBSTITUTION_PLACEHOLDER_REST);
                }
            }
            b'`' => {
                self.add_to_word(b'$');
                self.word.extend_from_slice(SUBSTITUTION_PLACEHOLDER_REST);
                self.position += 1;
                self.skip_backquoted();
            }
            b'<' if next_byte == Some(b'<') => {
                if self.byte_at(2) == Some(b'<') {
                    self.position += 3;
                } else {
                    self.position += 2;
                    self.note_here_document_end();
                }
            }
            b' ' | b'\t' | b'\r' => {
                self.end_word();
                self.position += 1;
            }
            b'\n' => {
                if self.word_is_open || !self.words.is_empty() {
                    self.end_simple_command(false);
                }
                self.position += 1;
                self.skip_here_documents();
            }
            b';' => {
                self.end_simple_command(false);
                self.position += 1;
            }
            b'&' => {
                let is_part_of_a_redirect = next_byte == Some(b'>')
                    || (self.position > 0 && self.bytes[self.position - 1] == b'>');
                if is_part_of_a_redirect {
                    self.add_to_word(byte);
                    self.position += 1;
                } else {
                    self.end_simple_command(false);
                    self.position += if next_byte == Some(b'&') { 2 } else { 1 };
                }
            }
            b'|' => {
                if next_byte == Some(b'|') {
                    self.end_simple_command(false);
                    self.position += 2;
                } else {
                    self.end_simple_command(true);
                    self.position += if next_byte == Some(b'&') { 2 } else { 1 };
                }
            }
            b'(' if self.is_at_a_function_definition() => {
                self.end_word();
                self.words
                    .insert(0, WORD_THAT_DEFINES_A_FUNCTION.to_owned());
                self.end_simple_command(false);
                self.position += self.bytes_to_the_next_closing_parenthesis() + 1;
            }
            b'(' | b')' => {
                self.end_simple_command(false);
                self.position += 1;
            }
            b'#' if !self.word_is_open => {
                while self.byte_at(0).is_some_and(|byte| byte != b'\n') {
                    self.position += 1;
                }
            }
            _ => {
                self.add_to_word(byte);
                self.position += 1;
            }
        }
    }

    fn is_at_a_function_definition(&self) -> bool {
        let words_before = self.words.len() + usize::from(self.word_is_open);
        words_before == 1
            && self.bytes[self.position + 1..]
                .iter()
                .find(|byte| !matches!(byte, b' ' | b'\t'))
                == Some(&b')')
    }

    fn bytes_to_the_next_closing_parenthesis(&self) -> usize {
        self.bytes[self.position..]
            .iter()
            .position(|byte| *byte == b')')
            .unwrap_or(0)
    }

    fn add_to_word(&mut self, byte: u8) {
        self.word.push(byte);
        self.word_is_open = true;
    }

    fn end_word(&mut self) {
        if self.word_is_open {
            self.words
                .push(String::from_utf8_lossy(&self.word).into_owned());
            self.word.clear();
            self.word_is_open = false;
        }
    }

    fn end_simple_command(&mut self, next_reads_a_pipe: bool) {
        self.end_word();
        if !self.words.is_empty() {
            self.simple_commands.push(SimpleCommand {
                words: std::mem::take(&mut self.words),
                reads_a_pipe: self.reads_a_pipe,
            });
        }
        self.reads_a_pipe = next_reads_a_pipe;
    }

    fn read_double_quoted(&mut self) {
        self.position += 1;
        self.word_is_open = true;
        while let Some(quoted_byte) = self.byte_at(0) {
            match quoted_byte {
                b'"' => {
                    self.position += 1;
                    return;
                }
                b'\\' => {
                    if let Some(escaped_byte) = self.byte_at(1).filter(|byte| *byte != b'\n') {
                        self.word.push(escaped_byte);
                    }
                    self.position += 2;
                }
                b'$' if self.byte_at(1) == Some(b'(') => {
                    self.word.push(b'$');
                    self.word.extend_from_slice(SUBSTITUTION_PLACEHOLDER_REST);
                    self.position += 1;
                    self.skip_substitution();
                }
                b'`' => {
                    self.word.push(b'$');
                    self.word.extend_from_slice(SUBSTITUTION_PLACEHOLDER_REST);
                    self.position += 1;
                    self.skip_backquoted();
                }
                _ => {
                    self.word.push(quoted_byte);
                    self.position += 1;
                }
            }
        }
    }

    fn skip_backquoted(&mut self) {
        while let Some(byte) = self.byte_at(0) {
            self.position += if byte == b'\\' { 2 } else { 1 };
            if byte == b'`' {
                return;
            }
        }
    }

    fn skip_substitution(&mut self) {
        let mut open_parentheses = 0usize;
        while let Some(byte) = self.byte_at(0) {
            match byte {
                b'(' => {
                    open_parentheses += 1;
                    self.position += 1;
                }
                b')' => {
                    self.position += 1;
                    open_parentheses = open_parentheses.saturating_sub(1);
                    if open_parentheses == 0 {
                        return;
                    }
                }
                b'\\' => self.position += 2,
                b'\'' => {
                    self.position += 1;
                    while let Some(quoted_byte) = self.byte_at(0) {
                        self.position += 1;
                        if quoted_byte == b'\'' {
                            break;
                        }
                    }
                }
                b'"' => self.skip_double_quoted(),
                b'`' => {
                    self.position += 1;
                    self.skip_backquoted();
                }
                b'<' if self.byte_at(1) == Some(b'<') => {
                    if self.byte_at(2) == Some(b'<') {
                        self.position += 3;
                    } else {
                        self.position += 2;
                        self.note_here_document_end();
                    }
                }
                b'\n' => {
                    self.position += 1;
                    self.skip_here_documents();
                }
                _ => self.position += 1,
            }
        }
    }

    fn skip_double_quoted(&mut self) {
        self.position += 1;
        while let Some(quoted_byte) = self.byte_at(0) {
            match quoted_byte {
                b'"' => {
                    self.position += 1;
                    return;
                }
                b'\\' => self.position += 2,
                b'$' if self.byte_at(1) == Some(b'(') => {
                    self.position += 1;
                    self.skip_substitution();
                }
                _ => self.position += 1,
            }
        }
    }

    fn note_here_document_end(&mut self) {
        if self.byte_at(0) == Some(b'-') {
            self.position += 1;
        }
        while self
            .byte_at(0)
            .is_some_and(|byte| byte == b' ' || byte == b'\t')
        {
            self.position += 1;
        }
        let mut here_document_end: Vec<u8> = Vec::new();
        while let Some(byte) = self.byte_at(0) {
            if matches!(
                byte,
                b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>'
            ) {
                break;
            }
            if !matches!(byte, b'\'' | b'"' | b'\\') {
                here_document_end.push(byte);
            }
            self.position += 1;
        }
        if !here_document_end.is_empty() {
            self.here_document_ends.push(here_document_end);
        }
    }

    fn skip_here_documents(&mut self) {
        for here_document_end in std::mem::take(&mut self.here_document_ends) {
            while self.position < self.bytes.len() {
                let line_start = self.position;
                let line_end = self.bytes[line_start..]
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(self.bytes.len(), |line_length| line_start + line_length);
                self.position = (line_end + 1).min(self.bytes.len());
                if self.bytes[line_start..line_end].trim_ascii() == here_document_end.as_slice() {
                    break;
                }
            }
        }
    }
}
