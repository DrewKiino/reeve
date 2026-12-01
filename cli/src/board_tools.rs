use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{json, Value};

use crate::board_citations::Citation;
use crate::board_code::{lines_of, outline_of, CodeRoots};
use crate::board_findings::{key_of_a_code_line, Board, Finding};

pub const READ_TOOL: &str = "read";
pub const SEARCH_TOOL: &str = "search";
pub const OUTLINE_TOOL: &str = "outline";
pub const FINDINGS_TOOL: &str = "findings";

const LINES_READ_WHEN_NO_LAST_LINE_IS_GIVEN: usize = 120;
const MOST_LINES_IN_ONE_RANGE: usize = 400;
const MOST_OUTLINE_ITEMS: usize = 250;
const HITS_WHEN_NO_COUNT_IS_GIVEN: usize = 40;
const MOST_HITS: usize = 200;
const FINDINGS_WHEN_NO_COUNT_IS_GIVEN: usize = 6;
const MOST_FINDINGS: usize = 20;
const MOST_CITATIONS_QUOTED_IN_A_FINDING: usize = 4;
const MOST_LINES_QUOTED_FOR_A_CITATION: usize = 6;
const LONGEST_LINE_SHOWN_CHARACTERS: usize = 220;
const SHORTEST_WORD_SEARCHED_FOR_CHARACTERS: usize = 3;
const MOST_FINDING_NUMBERS_NAMED: usize = 12;

pub struct BoardTools {
    code_roots: CodeRoots,
    board: Option<BoardOpened>,
}

struct BoardOpened {
    board: Board,
    files_cited_by_finding: Vec<Vec<Vec<PathBuf>>>,
    searchable_text_of_finding: Vec<String>,
}

struct LineRangeAsked {
    path_as_written: String,
    first_line: Option<usize>,
    last_line: Option<usize>,
}

impl BoardTools {
    pub fn open(code_roots: CodeRoots, board: Option<Board>) -> BoardTools {
        let board = board.map(|board| {
            let files_cited_by_finding = board
                .findings
                .iter()
                .map(|finding| {
                    finding
                        .citations
                        .iter()
                        .map(|citation| {
                            code_roots
                                .files_written_as(&citation.file_as_written)
                                .into_iter()
                                .cloned()
                                .collect()
                        })
                        .collect()
                })
                .collect();
            let searchable_text_of_finding = board
                .findings
                .iter()
                .map(|finding| {
                    format!(
                        "{} {} {}",
                        finding.under_heading.as_deref().unwrap_or(""),
                        finding.text,
                        finding
                            .citations
                            .iter()
                            .map(|citation| citation.file_as_written.as_str())
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                    .to_lowercase()
                })
                .collect();
            BoardOpened {
                board,
                files_cited_by_finding,
                searchable_text_of_finding,
            }
        });
        BoardTools { code_roots, board }
    }

    pub fn describe_what_was_opened(&self) -> String {
        let mut description = format!("{} files under", self.code_roots.file_count());
        for root in self.code_roots.roots() {
            let _ = write!(description, " {}", root.display());
        }
        if let Some(board) = &self.board {
            let citations_whose_file_was_found = board
                .files_cited_by_finding
                .iter()
                .flatten()
                .filter(|files_cited| !files_cited.is_empty())
                .count();
            let _ = write!(
                description,
                "\n{} findings from {} agents, and the file of {} of their {} citations exists here",
                board.board.findings.len(),
                board.board.agents.len(),
                citations_whose_file_was_found,
                board.board.citation_count(),
            );
        }
        description
    }

    pub fn instructions(&self) -> String {
        let mut instructions = String::from(
            "These tools are the only way to read the code. The code is under these folders, and every path may be written from one of them or in full:\n",
        );
        for root in self.code_roots.roots() {
            let _ = writeln!(instructions, "- {}", root.display());
        }
        instructions.push_str(
            "search finds a pattern and names the function each hit sits in. outline lists what a file or folder holds. read returns numbered lines of one or several ranges in one call.\n",
        );
        if self.board.is_some() {
            instructions.push_str(
                "findings returns what earlier agents on this project already established about a function, file or question, each with the file and line it rests on and the text those lines hold now. Ask findings before you read code to work something out: it is often already answered. A finding is another agent's claim, so judge it against the quoted lines, and read further only where it does not settle your question. read and outline name the findings that cite what they return.\n",
            );
        }
        instructions.push_str(
            "Send calls that do not depend on each other together in one response, and ask read for every range you need at once.",
        );
        instructions
    }

    pub fn definitions(&self) -> Value {
        let mut definitions = vec![
            json!({
                "name": SEARCH_TOOL,
                "description": "Find lines matching a regular expression. Each hit comes with its line number and the function or item it sits in.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "a regular expression; write alternatives as a|b"},
                        "path": {"type": "string", "description": "a file or folder to search in; everything when left out"},
                        "file_name_contains": {"type": "string", "description": "only files whose name contains this, such as .rs"},
                        "most_hits": {"type": "integer", "description": "40 when left out"}
                    },
                    "required": ["pattern"]
                }
            }),
            json!({
                "name": OUTLINE_TOOL,
                "description": "What a file holds: its line count and each function, type, impl and section with its line number. For a folder: its entries with their line counts.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "a file or a folder"}
                    },
                    "required": ["path"]
                }
            }),
            json!({
                "name": READ_TOOL,
                "description": "Numbered lines of one or several ranges, from one or several files, in one call.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "ranges": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "path": {"type": "string"},
                                    "first_line": {"type": "integer"},
                                    "last_line": {"type": "integer"}
                                },
                                "required": ["path"]
                            }
                        }
                    },
                    "required": ["ranges"]
                }
            }),
        ];
        if self.board.is_some() {
            definitions.push(json!({
                "name": FINDINGS_TOOL,
                "description": "What earlier agents on this project established, each finding with the file and line it rests on and the text those lines hold now. Give words to look for, a file, or both.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "about": {"type": "string", "description": "function names, file names and words the finding should mention"},
                        "file": {"type": "string", "description": "only findings that cite this file"},
                        "first_line": {"type": "integer", "description": "with file: only findings citing lines from here"},
                        "last_line": {"type": "integer", "description": "with file: only findings citing lines up to here"},
                        "numbers": {"type": "array", "items": {"type": "integer"}, "description": "findings by the numbers read and outline named"},
                        "most": {"type": "integer", "description": "6 when left out"}
                    }
                }
            }));
        }
        Value::Array(definitions)
    }

    pub fn call(&self, tool_name: &str, arguments: &Value) -> Result<String, String> {
        match tool_name {
            READ_TOOL => self.read(arguments),
            SEARCH_TOOL => self.search(arguments),
            OUTLINE_TOOL => self.outline(arguments),
            FINDINGS_TOOL if self.board.is_some() => self.findings(arguments),
            unknown_tool => Err(format!("there is no tool named {unknown_tool}")),
        }
    }

    fn read(&self, arguments: &Value) -> Result<String, String> {
        let ranges_asked = line_ranges_asked(arguments)?;
        let mut reply = String::new();
        for range_asked in ranges_asked {
            let file = match self.one_file_written_as(&range_asked.path_as_written) {
                Ok(file) => file,
                Err(why_not) => {
                    let _ = writeln!(reply, "== {}\n{why_not}", range_asked.path_as_written);
                    continue;
                }
            };
            let lines = match lines_of(file) {
                Ok(lines) => lines,
                Err(why_not) => {
                    let _ = writeln!(reply, "== {}\n{why_not}", self.code_roots.path_shown(file));
                    continue;
                }
            };
            let first_line = range_asked
                .first_line
                .unwrap_or(1)
                .clamp(1, lines.len().max(1));
            let last_line_asked = range_asked
                .last_line
                .unwrap_or(first_line + LINES_READ_WHEN_NO_LAST_LINE_IS_GIVEN - 1);
            let last_line = last_line_asked
                .min(first_line + MOST_LINES_IN_ONE_RANGE - 1)
                .min(lines.len());
            let _ = writeln!(
                reply,
                "== {} lines {first_line}-{last_line} of {}",
                self.code_roots.path_shown(file),
                lines.len()
            );
            for line_number in first_line..=last_line {
                let _ = writeln!(reply, "{line_number}\t{}", lines[line_number - 1]);
            }
            if last_line < last_line_asked.min(lines.len()) {
                let _ = writeln!(
                    reply,
                    "[cut at {MOST_LINES_IN_ONE_RANGE} lines; ask for the next range]"
                );
            }
            let findings_citing_these_lines =
                self.findings_citing(file, Some((first_line, last_line)));
            if !findings_citing_these_lines.is_empty() {
                let _ = writeln!(
                    reply,
                    "[{} earlier findings cite these lines: numbers {}]",
                    findings_citing_these_lines.len(),
                    numbers_named(&findings_citing_these_lines)
                );
            }
        }
        Ok(reply)
    }

    fn outline(&self, arguments: &Value) -> Result<String, String> {
        let path_as_written = text_argument(arguments, "path").ok_or("outline needs a path")?;
        if let Some(folder) = self.code_roots.folder_written_as(path_as_written) {
            let mut reply = format!("== {}/\n", self.code_roots.path_shown(&folder));
            for folder_entry in self.code_roots.entries_of(&folder) {
                let _ = if folder_entry.is_folder {
                    writeln!(
                        reply,
                        "{}/\t{} files",
                        folder_entry.name, folder_entry.lines_or_files
                    )
                } else {
                    writeln!(
                        reply,
                        "{}\t{} lines",
                        folder_entry.name, folder_entry.lines_or_files
                    )
                };
            }
            return Ok(reply);
        }
        let file = self.one_file_written_as(path_as_written)?;
        let lines = lines_of(file)?;
        let outline_items = outline_of(&lines, file);
        let mut reply = format!(
            "== {} {} lines, {} items\n",
            self.code_roots.path_shown(file),
            lines.len(),
            outline_items.len()
        );
        for outline_item in outline_items.iter().take(MOST_OUTLINE_ITEMS) {
            let _ = writeln!(
                reply,
                "{}\t{}{}",
                outline_item.line_number,
                " ".repeat(outline_item.indentation.min(8)),
                shortened(&outline_item.signature)
            );
        }
        if outline_items.len() > MOST_OUTLINE_ITEMS {
            let _ = writeln!(
                reply,
                "[cut at {MOST_OUTLINE_ITEMS} items; search inside this file for a name]"
            );
        }
        let findings_citing_this_file = self.findings_citing(file, None);
        if !findings_citing_this_file.is_empty() {
            let _ = writeln!(
                reply,
                "[{} earlier findings cite this file; findings with file set to it shows them]",
                findings_citing_this_file.len()
            );
        }
        Ok(reply)
    }

    fn search(&self, arguments: &Value) -> Result<String, String> {
        let pattern_as_written =
            text_argument(arguments, "pattern").ok_or("search needs a pattern")?;
        let pattern_in_this_syntax = pattern_as_written
            .replace("\\|", "|")
            .replace("\\(", "(")
            .replace("\\)", ")");
        let mut reply = String::new();
        let pattern = match Regex::new(&pattern_in_this_syntax) {
            Ok(pattern) => pattern,
            Err(_) => {
                let _ = writeln!(
                    reply,
                    "[the pattern is not a regular expression, so it was searched for as plain text]"
                );
                Regex::new(&regex::escape(pattern_as_written))
                    .map_err(|error| format!("the pattern cannot be searched for: {error}"))?
            }
        };
        let search_under = match text_argument(arguments, "path") {
            Some(path_as_written) => Some(self.file_or_folder_written_as(path_as_written)?),
            None => None,
        };
        let most_hits = count_argument(arguments, "most_hits")
            .unwrap_or(HITS_WHEN_NO_COUNT_IS_GIVEN)
            .min(MOST_HITS);
        let search_outcome = self.code_roots.search(
            &pattern,
            search_under.as_deref(),
            text_argument(arguments, "file_name_contains"),
            most_hits,
        );
        let _ = writeln!(
            reply,
            "{} hits in {} files",
            search_outcome.hits.len() + search_outcome.hits_left_out,
            search_outcome.files_with_hits
        );
        let mut file_of_the_last_hit: Option<&Path> = None;
        for search_hit in search_outcome.hits.iter() {
            if file_of_the_last_hit != Some(search_hit.file.as_path()) {
                let _ = writeln!(reply, "== {}", self.code_roots.path_shown(&search_hit.file));
                file_of_the_last_hit = Some(search_hit.file.as_path());
            }
            let _ = match &search_hit.inside {
                Some(item_it_sits_in) => writeln!(
                    reply,
                    "{}\t{}\t[in {}]",
                    search_hit.line_number,
                    shortened(&search_hit.line),
                    shortened(item_it_sits_in)
                ),
                None => writeln!(
                    reply,
                    "{}\t{}",
                    search_hit.line_number,
                    shortened(&search_hit.line)
                ),
            };
        }
        if search_outcome.hits_left_out > 0 {
            let _ = writeln!(
                reply,
                "[{} more hits not shown; narrow the pattern or the path, or raise most_hits]",
                search_outcome.hits_left_out
            );
        }
        Ok(reply)
    }

    fn findings(&self, arguments: &Value) -> Result<String, String> {
        let Some(board) = &self.board else {
            return Err("there is no board".to_owned());
        };
        let most_findings = count_argument(arguments, "most")
            .unwrap_or(FINDINGS_WHEN_NO_COUNT_IS_GIVEN)
            .min(MOST_FINDINGS);
        let numbers_asked: Vec<usize> = arguments
            .get("numbers")
            .and_then(Value::as_array)
            .map(|numbers| {
                numbers
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|number| number as usize)
                    .collect()
            })
            .unwrap_or_default();
        let mut finding_indexes: Vec<usize> = if numbers_asked.is_empty() {
            (0..board.board.findings.len()).collect()
        } else {
            numbers_asked
                .iter()
                .filter(|number| **number >= 1 && **number <= board.board.findings.len())
                .map(|number| number - 1)
                .collect()
        };
        if let Some(file_as_written) = text_argument(arguments, "file") {
            let file = self.one_file_written_as(file_as_written)?;
            let line_range = match (
                count_argument(arguments, "first_line"),
                count_argument(arguments, "last_line"),
            ) {
                (None, None) => None,
                (first_line, last_line) => {
                    Some((first_line.unwrap_or(1), last_line.unwrap_or(usize::MAX)))
                }
            };
            let citing_the_file: BTreeSet<usize> = self
                .findings_citing(file, line_range)
                .into_iter()
                .map(|finding_number| finding_number - 1)
                .collect();
            finding_indexes.retain(|finding_index| citing_the_file.contains(finding_index));
        }
        if let Some(about) = text_argument(arguments, "about") {
            let words = words_searched_for(about);
            let mut scored: Vec<(f64, usize)> = finding_indexes
                .iter()
                .map(|finding_index| {
                    (
                        self.how_well_a_finding_matches(board, *finding_index, &words),
                        *finding_index,
                    )
                })
                .filter(|(score, _)| *score > 0.0)
                .collect();
            scored.sort_by(
                |(earlier_score, earlier_index), (later_score, later_index)| {
                    later_score
                        .total_cmp(earlier_score)
                        .then(earlier_index.cmp(later_index))
                },
            );
            finding_indexes = scored
                .into_iter()
                .map(|(_, finding_index)| finding_index)
                .collect();
        }
        if finding_indexes.is_empty() {
            return Ok("no earlier finding matches; read the code".to_owned());
        }
        let mut reply = String::new();
        for finding_index in finding_indexes.iter().take(most_findings) {
            self.write_finding(&mut reply, board, *finding_index);
        }
        if finding_indexes.len() > most_findings {
            let _ = writeln!(
                reply,
                "[{} more findings match: numbers {}]",
                finding_indexes.len() - most_findings,
                numbers_named(
                    &finding_indexes[most_findings..]
                        .iter()
                        .map(|finding_index| finding_index + 1)
                        .collect::<Vec<_>>()
                )
            );
        }
        Ok(reply)
    }

    fn write_finding(&self, reply: &mut String, board: &BoardOpened, finding_index: usize) {
        let finding: &Finding = &board.board.findings[finding_index];
        let agent = &board.board.agents[finding.agent_index];
        let _ = writeln!(
            reply,
            "#{} from the agent \"{}\", finished {}{}",
            finding.finding_id,
            agent.description,
            agent.finished_at,
            finding
                .under_heading
                .as_ref()
                .map(|heading| format!(", under \"{heading}\""))
                .unwrap_or_default()
        );
        let _ = writeln!(reply, "{}", finding.text);
        let files_cited = &board.files_cited_by_finding[finding_index];
        for (citation, files) in finding
            .citations
            .iter()
            .zip(files_cited)
            .take(MOST_CITATIONS_QUOTED_IN_A_FINDING)
        {
            self.write_what_a_citation_holds_now(reply, citation, files, &agent.keys_of_lines_read);
        }
        if finding.citations.len() > MOST_CITATIONS_QUOTED_IN_A_FINDING {
            let _ = writeln!(
                reply,
                "  [{} more citations not quoted]",
                finding.citations.len() - MOST_CITATIONS_QUOTED_IN_A_FINDING
            );
        }
        reply.push('\n');
    }

    fn write_what_a_citation_holds_now(
        &self,
        reply: &mut String,
        citation: &Citation,
        files: &[PathBuf],
        keys_of_lines_the_agent_read: &BTreeSet<u64>,
    ) {
        let cited_as = if citation.first_line == citation.last_line {
            format!("{}:{}", citation.file_as_written, citation.first_line)
        } else {
            format!(
                "{}:{}-{}",
                citation.file_as_written, citation.first_line, citation.last_line
            )
        };
        let Some(file) = files.first() else {
            let _ = writeln!(
                reply,
                "  {cited_as}: no file of that name is in the code now"
            );
            return;
        };
        let Ok(lines) = lines_of(file) else {
            return;
        };
        if citation.first_line > lines.len() {
            let _ = writeln!(
                reply,
                "  {cited_as}: {} now has {} lines, so the code changed",
                self.code_roots.path_shown(file),
                lines.len()
            );
            return;
        }
        let last_line_quoted = citation
            .last_line
            .min(citation.first_line + MOST_LINES_QUOTED_FOR_A_CITATION - 1)
            .min(lines.len());
        let lines_quoted = &lines[citation.first_line - 1..last_line_quoted];
        let keys_of_lines_quoted: Vec<u64> = lines_quoted
            .iter()
            .filter_map(|line| key_of_a_code_line(line))
            .collect();
        let how_it_compares = if keys_of_lines_quoted.is_empty() {
            ""
        } else if keys_of_lines_quoted
            .iter()
            .all(|key| keys_of_lines_the_agent_read.contains(key))
        {
            ", text that agent read"
        } else {
            ", NOT the text that agent read: the code changed or moved, so search for it"
        };
        let _ = writeln!(
            reply,
            "  {cited_as} is {}{}{how_it_compares}. It holds now:",
            self.code_roots.path_shown(file),
            if files.len() > 1 {
                " (one of several files of that name)"
            } else {
                ""
            },
        );
        for (line_offset, line) in lines_quoted.iter().enumerate() {
            let _ = writeln!(
                reply,
                "  {}\t{}",
                citation.first_line + line_offset,
                shortened(line.trim_end())
            );
        }
    }

    fn how_well_a_finding_matches(
        &self,
        board: &BoardOpened,
        finding_index: usize,
        words: &[String],
    ) -> f64 {
        let finding_count = board.searchable_text_of_finding.len() as f64;
        words
            .iter()
            .filter(|word| board.searchable_text_of_finding[finding_index].contains(word.as_str()))
            .map(|word| {
                let findings_with_the_word = board
                    .searchable_text_of_finding
                    .iter()
                    .filter(|searchable_text| searchable_text.contains(word.as_str()))
                    .count() as f64;
                (1.0 + finding_count / findings_with_the_word).ln()
            })
            .sum()
    }

    fn findings_citing(&self, file: &Path, line_range: Option<(usize, usize)>) -> Vec<usize> {
        let Some(board) = &self.board else {
            return Vec::new();
        };
        board
            .board
            .findings
            .iter()
            .zip(&board.files_cited_by_finding)
            .filter(|(finding, files_cited)| {
                finding
                    .citations
                    .iter()
                    .zip(files_cited.iter())
                    .any(|(citation, files)| {
                        files.iter().any(|cited_file| cited_file == file)
                            && line_range.is_none_or(|(first_line, last_line)| {
                                citation.first_line <= last_line && citation.last_line >= first_line
                            })
                    })
            })
            .map(|(finding, _)| finding.finding_id)
            .collect()
    }

    fn one_file_written_as(&self, path_as_written: &str) -> Result<&PathBuf, String> {
        let files = self.code_roots.files_written_as(path_as_written);
        match files.as_slice() {
            [] => Err(format!(
                "no file is written as {path_as_written}; outline a folder to see what it holds"
            )),
            [only_file] => Ok(only_file),
            several_files => Err(format!(
                "{path_as_written} names {} files, so write more of the path: {}",
                several_files.len(),
                several_files
                    .iter()
                    .map(|file| self.code_roots.path_shown(file))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    fn file_or_folder_written_as(&self, path_as_written: &str) -> Result<PathBuf, String> {
        if let Some(folder) = self.code_roots.folder_written_as(path_as_written) {
            return Ok(folder);
        }
        self.one_file_written_as(path_as_written).cloned()
    }
}

fn line_ranges_asked(arguments: &Value) -> Result<Vec<LineRangeAsked>, String> {
    let ranges_given: Vec<&Value> = match arguments.get("ranges").and_then(Value::as_array) {
        Some(ranges) => ranges.iter().collect(),
        None => vec![arguments],
    };
    let ranges_asked: Vec<LineRangeAsked> = ranges_given
        .into_iter()
        .filter_map(|range_given| {
            Some(LineRangeAsked {
                path_as_written: text_argument(range_given, "path")?.to_owned(),
                first_line: count_argument(range_given, "first_line"),
                last_line: count_argument(range_given, "last_line"),
            })
        })
        .collect();
    if ranges_asked.is_empty() {
        return Err("read needs ranges, each with a path".to_owned());
    }
    Ok(ranges_asked)
}

fn text_argument<'arguments>(arguments: &'arguments Value, name: &str) -> Option<&'arguments str> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn count_argument(arguments: &Value, name: &str) -> Option<usize> {
    arguments
        .get(name)
        .and_then(Value::as_u64)
        .map(|count| count as usize)
}

fn words_searched_for(about: &str) -> Vec<String> {
    let mut words: Vec<String> = about
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| word.chars().count() >= SHORTEST_WORD_SEARCHED_FOR_CHARACTERS)
        .map(str::to_lowercase)
        .collect();
    words.sort();
    words.dedup();
    words
}

fn numbers_named(finding_numbers: &[usize]) -> String {
    let mut named = finding_numbers
        .iter()
        .take(MOST_FINDING_NUMBERS_NAMED)
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if finding_numbers.len() > MOST_FINDING_NUMBERS_NAMED {
        let _ = write!(
            named,
            " and {} more",
            finding_numbers.len() - MOST_FINDING_NUMBERS_NAMED
        );
    }
    named
}

fn shortened(line: &str) -> String {
    if line.chars().count() <= LONGEST_LINE_SHOWN_CHARACTERS {
        return line.to_owned();
    }
    let mut shortened: String = line.chars().take(LONGEST_LINE_SHOWN_CHARACTERS).collect();
    shortened.push_str("...");
    shortened
}
