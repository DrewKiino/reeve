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
        flags_that_take_a_value: &["--store"],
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

pub fn programs_a_shell_command_runs(shell_command: &str) -> Vec<ProgramRun> {
    let mut names_defined = NamesTheCommandDefines::default();
    let mut program_runs: Vec<ProgramRun> = Vec::new();
    for simple_command in ShellReader::read(shell_command) {
        let program_run = names_defined.program_run_of(&simple_command.words, 0);
        if simple_command.reads_a_pipe {
            continue;
        }
        let Some(program_run) = program_run else {
            continue;
        };
        if !program_runs.contains(&program_run) {
            program_runs.push(program_run);
        }
    }
    program_runs
}

#[derive(Default)]
struct NamesTheCommandDefines {
    functions: Vec<String>,
    variables: Vec<(String, String)>,
}

impl NamesTheCommandDefines {
    fn program_run_of(
        &mut self,
        words: &[String],
        variables_followed: usize,
    ) -> Option<ProgramRun> {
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
            if !PROGRAMS_THAT_RUN_ANOTHER_PROGRAM.contains(&last_path_part(first_word)) {
                break;
            }
            let takes_a_duration_first =
                last_path_part(first_word) == PROGRAM_THAT_TAKES_A_DURATION_FIRST;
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
                return self.program_run_of(&words_with_the_value, variables_followed + 1);
            }
        }
        let program = last_path_part(program_word);
        if program.is_empty() {
            return None;
        }
        Some(ProgramRun {
            program: program.to_owned(),
            subcommand: subcommand_of(program, arguments),
        })
    }

    fn value_of_a_variable_standing_alone(&self, word: &str) -> Option<String> {
        let variable_name = word
            .strip_prefix('$')?
            .trim_start_matches('{')
            .trim_end_matches('}');
        self.variables
            .iter()
            .rev()
            .find(|(name, _)| name == variable_name)
            .map(|(_, value)| value.clone())
            .filter(|value| {
                !value.trim().is_empty() && !value.starts_with(SUBSTITUTION_PLACEHOLDER_START)
            })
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

fn last_path_part(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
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
