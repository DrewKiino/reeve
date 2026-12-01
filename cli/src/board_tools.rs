use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{json, Value};

use crate::board_code::{item_spans_of, lines_of, CodeRoots, Definition, SearchHit};
use crate::board_findings::Board;
use crate::board_known::{known_places, KnownPlace, Standing};

pub const ABOUT_TOOL: &str = "about";
pub const FINDINGS_TOOL: &str = "findings";
pub const SEARCH_TOOL: &str = "search";
pub const OUTLINE_TOOL: &str = "outline";
pub const READ_TOOL: &str = "read";

const LINES_READ_WHEN_NO_LAST_LINE_IS_GIVEN: usize = 120;
const MOST_LINES_IN_ONE_RANGE: usize = 400;
const MOST_OUTLINE_ITEMS: usize = 250;
const MOST_HITS_COUNTED: usize = 400;
const MOST_HITS_SHOWN_AS_LINES_UNASKED: usize = 15;
const KNOWN_WHEN_NO_COUNT_IS_GIVEN: usize = 6;
const MOST_KNOWN: usize = 20;
const KNOWN_LEADING_A_SEARCH_OR_READ: usize = 3;
const MOST_DEFINITIONS_SHOWN: usize = 3;
const MOST_USES_SHOWN_AS_LINES: usize = 10;
const MOST_FILES_NAMED: usize = 12;
const MOST_ITEMS_NAMED_IN_A_FILE: usize = 4;
const MOST_LINE_NUMBERS_NAMED_IN_AN_ITEM: usize = 6;
const MOST_TOP_ITEMS_OF_A_FILE: usize = 40;
const MOST_CLAIMS_IN_FULL_AT_A_PLACE: usize = 4;
const MOST_LINES_QUOTED_AT_A_PLACE: usize = 12;
const LONGEST_LINE_SHOWN_CHARACTERS: usize = 200;
const SHORTEST_WORD_SEARCHED_FOR_CHARACTERS: usize = 3;

pub struct BoardTools {
    code_roots: CodeRoots,
    board: Option<Board>,
    known_places: Vec<KnownPlace>,
}

struct LineRangeAsked {
    path_as_written: String,
    first_line: Option<usize>,
    last_line: Option<usize>,
}

impl BoardTools {
    pub fn open(code_roots: CodeRoots, board: Option<Board>) -> BoardTools {
        let known_places = board
            .as_ref()
            .map(|board| known_places(board, &code_roots))
            .unwrap_or_default();
        BoardTools {
            code_roots,
            board,
            known_places,
        }
    }

    pub fn describe_what_was_opened(&self) -> String {
        let mut description = format!(
            "{} files and {} definitions under",
            self.code_roots.file_count(),
            self.code_roots.definition_count()
        );
        for root in self.code_roots.roots() {
            let _ = write!(description, " {}", root.display());
        }
        if let Some(board) = &self.board {
            let places_standing = |standing: Standing| {
                self.known_places
                    .iter()
                    .filter(|known_place| known_place.standing == standing)
                    .count()
            };
            let _ = write!(
                description,
                "\n{} findings from {} agents, merged into {} known places: {} unchanged, {} that may have moved, {} changed since, {} not checked\n{} places were reached by two or more agents",
                board.findings.len(),
                board.agents.len(),
                self.known_places.len(),
                places_standing(Standing::Unchanged),
                places_standing(Standing::MayHaveMoved),
                places_standing(Standing::Changed),
                places_standing(Standing::NotChecked),
                self.known_places
                    .iter()
                    .filter(|known_place| known_place.agents_that_reached_it >= 2)
                    .count(),
            );
        }
        description
    }

    pub fn instructions(&self) -> String {
        let mut instructions = String::from(
            "These tools are the only way to read the code. The code is under these folders, and a path may be written from one of them, in full, or as a file name alone:\n",
        );
        for root in self.code_roots.roots() {
            let _ = writeln!(instructions, "- {}", root.display());
        }
        if self.board.is_some() {
            instructions.push_str(
                "Earlier agents on this project already worked out much of this code, and the tools hold what they found. Every reply gives the short answer first and names what to ask for to go deeper, so ask for more only where the short answer does not settle your question.\nStart with about. Give it a function or type name, a file, a file and lines, or a few words. It returns where the thing is, what is already known about it, and where it is used. Each known line is marked K with a number, how many agents reached it on their own, and whether the cited text still stands, and it quotes the line it rests on with its path and line number. Treat one that several agents reached and whose text is unchanged as established. Check the others against the quoted line.\nfindings gives the full claims behind K numbers. search and read give raw hits and raw lines, and lead with anything known about what they return.\n",
            );
        } else {
            instructions.push_str(
                "Every reply gives the short answer first and names what to ask for to go deeper. Start with about: give it a function or type name or a file, and it returns where the thing is and where it is used. search and read give raw hits and raw lines.\n",
            );
        }
        instructions.push_str(
            "Send calls that do not depend on each other together in one response, and ask read for every range you need at once.",
        );
        instructions
    }

    pub fn definitions(&self) -> Value {
        let mut definitions = vec![json!({
            "name": ABOUT_TOOL,
            "description": "The short answer about a function, type, file, or topic: where it is, what is already known about it with the line each fact rests on, and where it is used. Ask this first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "subject": {"type": "string", "description": "a function or type name, a file, a file with lines such as stylo.rs:200-260, or a few words"},
                    "most": {"type": "integer", "description": "how many known facts to return; 6 when left out"}
                },
                "required": ["subject"]
            }
        })];
        if self.board.is_some() {
            definitions.push(json!({
                "name": FINDINGS_TOOL,
                "description": "The full claims behind K numbers that about, search or read named, with who made each and the lines they rest on.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "known": {"type": "array", "items": {"type": "integer"}, "description": "K numbers"}
                    },
                    "required": ["known"]
                }
            }));
        }
        definitions.push(json!({
            "name": SEARCH_TOOL,
            "description": "Find lines matching a regular expression. Leads with what is known at the hits. A few hits come as lines with the function each sits in; many come counted by file and function.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "a regular expression; write alternatives as a|b"},
                    "path": {"type": "string", "description": "a file or folder to search in; everything when left out"},
                    "file_name_contains": {"type": "string", "description": "only files whose name contains this, such as .rs"},
                    "most_hits": {"type": "integer", "description": "give this to get that many hits as lines however many there are"}
                },
                "required": ["pattern"]
            }
        }));
        definitions.push(json!({
            "name": OUTLINE_TOOL,
            "description": "What a file holds: each function, type and section with its lines. For a folder: its entries with their line counts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "a file or a folder"}
                },
                "required": ["path"]
            }
        }));
        definitions.push(json!({
            "name": READ_TOOL,
            "description": "Numbered lines of one or several ranges, from one or several files, in one call. Leads with what is known about those lines.",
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
        }));
        Value::Array(definitions)
    }

    pub fn call(&self, tool_name: &str, arguments: &Value) -> Result<String, String> {
        match tool_name {
            ABOUT_TOOL => self.about(arguments),
            FINDINGS_TOOL if self.board.is_some() => self.findings(arguments),
            SEARCH_TOOL => self.search(arguments),
            OUTLINE_TOOL => self.outline(arguments),
            READ_TOOL => self.read(arguments),
            unknown_tool => Err(format!("there is no tool named {unknown_tool}")),
        }
    }

    fn about(&self, arguments: &Value) -> Result<String, String> {
        let subject = text_argument(arguments, "subject").ok_or("about needs a subject")?;
        let most_known = count_argument(arguments, "most")
            .unwrap_or(KNOWN_WHEN_NO_COUNT_IS_GIVEN)
            .min(MOST_KNOWN);
        let (path_as_written, lines_asked) = path_and_lines_of(subject);
        let files = self.code_roots.files_written_as(path_as_written);
        if let [only_file] = files.as_slice() {
            return Ok(self.about_a_file(only_file, lines_asked, most_known));
        }
        if files.len() > 1 {
            return Err(self.several_files_message(path_as_written, &files));
        }
        let name = subject.rsplit("::").next().unwrap_or(subject).trim();
        let definitions = self.code_roots.definitions_named(name);
        if !definitions.is_empty() {
            return Ok(self.about_a_name(name, definitions, most_known));
        }
        Ok(self.about_words(subject, most_known))
    }

    fn about_a_name(&self, name: &str, definitions: &[Definition], most_known: usize) -> String {
        let mut reply = String::new();
        for definition in definitions.iter().take(MOST_DEFINITIONS_SHOWN) {
            let _ = writeln!(
                reply,
                "{name} is at {}:{}-{}\n  {}\t{}",
                self.code_roots.path_shown(&definition.file),
                definition.first_line,
                definition.last_line,
                definition.first_line,
                shortened(&definition.signature)
            );
        }
        if definitions.len() > MOST_DEFINITIONS_SHOWN {
            let _ = writeln!(
                reply,
                "[{} more definitions of that name: {}]",
                definitions.len() - MOST_DEFINITIONS_SHOWN,
                definitions[MOST_DEFINITIONS_SHOWN..]
                    .iter()
                    .take(MOST_FILES_NAMED)
                    .map(|definition| format!(
                        "{}:{}",
                        self.code_roots.path_shown(&definition.file),
                        definition.first_line
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let name_in_lowercase = name.to_lowercase();
        let is_inside_a_definition = |known_place: &KnownPlace| {
            definitions
                .iter()
                .take(MOST_DEFINITIONS_SHOWN)
                .any(|definition| {
                    known_place.file == definition.file
                        && known_place.overlaps(definition.first_line, definition.last_line)
                })
        };
        let mut known_numbers: Vec<usize> = self
            .known_places
            .iter()
            .enumerate()
            .filter(|(_, known_place)| {
                is_inside_a_definition(known_place)
                    || known_place.searchable_text.contains(&name_in_lowercase)
            })
            .map(|(place_index, _)| place_index)
            .collect();
        known_numbers.sort_by_key(|place_index| {
            let known_place = &self.known_places[*place_index];
            (
                !is_inside_a_definition(known_place),
                !known_place
                    .what_a_reply_shows()
                    .contains(&name_in_lowercase),
                known_place.warmth(),
            )
        });
        self.write_known(
            &mut reply,
            "Known about it, warmest first:",
            &known_numbers,
            most_known,
        );
        if let Ok(uses_of_the_name) = Regex::new(&format!(r"\b{}\b", regex::escape(name))) {
            let search_outcome =
                self.code_roots
                    .search(&uses_of_the_name, None, None, MOST_HITS_COUNTED);
            let uses: Vec<&SearchHit> = search_outcome
                .hits
                .iter()
                .filter(|search_hit| {
                    !definitions.iter().any(|definition| {
                        definition.file == search_hit.file
                            && definition.first_line == search_hit.line_number
                    })
                })
                .collect();
            let _ = writeln!(reply, "Used in {} places:", uses.len());
            if uses.len() <= MOST_USES_SHOWN_AS_LINES {
                self.write_hits_as_lines(&mut reply, &uses);
            } else {
                self.write_hits_counted(&mut reply, &uses);
            }
        }
        self.write_how_to_go_deeper(&mut reply);
        reply
    }

    fn about_a_file(
        &self,
        file: &Path,
        lines_asked: Option<(usize, usize)>,
        most_known: usize,
    ) -> String {
        let lines = lines_of(file).unwrap_or_default();
        let mut reply = format!(
            "{} has {} lines\n",
            self.code_roots.path_shown(file),
            lines.len()
        );
        let mut known_numbers = self.known_in(file, lines_asked);
        self.warmest_first(&mut known_numbers);
        self.write_known(
            &mut reply,
            "Known about it, warmest first:",
            &known_numbers,
            most_known,
        );
        let item_spans = item_spans_of(&lines, file);
        let items_to_name: Vec<_> = item_spans
            .iter()
            .filter(|item_span| match lines_asked {
                Some((first_line, last_line)) => {
                    item_span.first_line <= last_line && item_span.last_line >= first_line
                }
                None => item_span.indentation == 0,
            })
            .collect();
        let _ = writeln!(reply, "It holds:");
        for item_span in items_to_name.iter().take(MOST_TOP_ITEMS_OF_A_FILE) {
            let _ = writeln!(
                reply,
                "  {}-{}\t{}",
                item_span.first_line,
                item_span.last_line,
                shortened(&item_span.signature)
            );
        }
        if items_to_name.len() > MOST_TOP_ITEMS_OF_A_FILE {
            let _ = writeln!(
                reply,
                "  [{} more; outline shows every item]",
                items_to_name.len() - MOST_TOP_ITEMS_OF_A_FILE
            );
        }
        self.write_how_to_go_deeper(&mut reply);
        reply
    }

    fn about_words(&self, subject: &str, most_known: usize) -> String {
        let words = words_searched_for(subject);
        let mut scored: Vec<(usize, usize)> = self
            .known_places
            .iter()
            .enumerate()
            .map(|(place_index, known_place)| {
                (
                    words
                        .iter()
                        .filter(|word| known_place.searchable_text.contains(word.as_str()))
                        .count(),
                    place_index,
                )
            })
            .filter(|(words_matched, _)| *words_matched > 0)
            .collect();
        scored.sort_by_key(|(words_matched, place_index)| {
            let known_place = &self.known_places[*place_index];
            let what_the_reply_shows = known_place.what_a_reply_shows();
            let words_in_what_the_reply_shows = words
                .iter()
                .filter(|word| what_the_reply_shows.contains(word.as_str()))
                .count();
            (
                std::cmp::Reverse(words_in_what_the_reply_shows),
                std::cmp::Reverse(*words_matched),
                known_place.warmth(),
            )
        });
        let known_numbers: Vec<usize> = scored
            .into_iter()
            .map(|(_, place_index)| place_index)
            .collect();
        let mut reply = String::new();
        if known_numbers.is_empty() {
            let _ = writeln!(
                reply,
                "Nothing is named {subject} and nothing known mentions it. Search for it."
            );
            return reply;
        }
        self.write_known(
            &mut reply,
            "Known, closest first:",
            &known_numbers,
            most_known,
        );
        self.write_how_to_go_deeper(&mut reply);
        reply
    }

    fn findings(&self, arguments: &Value) -> Result<String, String> {
        let Some(board) = &self.board else {
            return Err("there is no board".to_owned());
        };
        let known_numbers: Vec<usize> = arguments
            .get("known")
            .and_then(Value::as_array)
            .map(|numbers| {
                numbers
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|number| number as usize)
                    .filter(|number| *number >= 1 && *number <= self.known_places.len())
                    .map(|number| number - 1)
                    .collect()
            })
            .unwrap_or_default();
        if known_numbers.is_empty() {
            return Err("findings needs known, a list of K numbers".to_owned());
        }
        let mut reply = String::new();
        for place_index in known_numbers {
            let known_place = &self.known_places[place_index];
            self.write_known_place(&mut reply, place_index);
            if let Ok(lines) = lines_of(&known_place.file) {
                let last_line_quoted = known_place
                    .last_line
                    .min(known_place.first_line + MOST_LINES_QUOTED_AT_A_PLACE - 1)
                    .min(lines.len());
                for line_number in known_place.first_line..=last_line_quoted {
                    let _ = writeln!(
                        reply,
                        "  {line_number}\t{}",
                        shortened(lines[line_number - 1].trim_end())
                    );
                }
            }
            for finding_index in known_place
                .finding_indexes
                .iter()
                .take(MOST_CLAIMS_IN_FULL_AT_A_PLACE)
            {
                let finding = &board.findings[*finding_index];
                let agent = &board.agents[finding.agent_index];
                let _ = writeln!(
                    reply,
                    "  from \"{}\", finished {}{}:\n  {}",
                    agent.description,
                    agent.finished_at,
                    finding
                        .under_heading
                        .as_ref()
                        .map(|heading| format!(", under \"{heading}\""))
                        .unwrap_or_default(),
                    finding.text.replace('\n', "\n  ")
                );
            }
            if known_place.finding_indexes.len() > MOST_CLAIMS_IN_FULL_AT_A_PLACE {
                let _ = writeln!(
                    reply,
                    "  [{} more claims at this place]",
                    known_place.finding_indexes.len() - MOST_CLAIMS_IN_FULL_AT_A_PLACE
                );
            }
            reply.push('\n');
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
        let hits_asked_as_lines = count_argument(arguments, "most_hits");
        let search_outcome = self.code_roots.search(
            &pattern,
            search_under.as_deref(),
            text_argument(arguments, "file_name_contains"),
            MOST_HITS_COUNTED,
        );
        let hits: Vec<&SearchHit> = search_outcome.hits.iter().collect();
        let _ = writeln!(
            reply,
            "{} hits in {} files",
            hits.len() + search_outcome.hits_left_out,
            search_outcome.files_with_hits
        );
        let mut known_numbers: Vec<usize> = self
            .known_places
            .iter()
            .enumerate()
            .filter(|(_, known_place)| {
                hits.iter().any(|search_hit| {
                    search_hit.file == known_place.file
                        && known_place.overlaps(search_hit.line_number, search_hit.line_number)
                })
            })
            .map(|(place_index, _)| place_index)
            .collect();
        self.warmest_first(&mut known_numbers);
        self.write_known(
            &mut reply,
            "Known at these hits, warmest first:",
            &known_numbers,
            KNOWN_LEADING_A_SEARCH_OR_READ,
        );
        match hits_asked_as_lines {
            Some(most_hits) => {
                self.write_hits_as_lines(&mut reply, &hits[..hits.len().min(most_hits)]);
            }
            None if hits.len() <= MOST_HITS_SHOWN_AS_LINES_UNASKED => {
                self.write_hits_as_lines(&mut reply, &hits);
            }
            None => {
                self.write_hits_counted(&mut reply, &hits);
                let _ = writeln!(
                    reply,
                    "[counted, not listed: narrow the pattern or the path, or give most_hits for the lines]"
                );
            }
        }
        Ok(reply)
    }

    fn outline(&self, arguments: &Value) -> Result<String, String> {
        let path_as_written = text_argument(arguments, "path").ok_or("outline needs a path")?;
        if let Some(folder) = self.code_roots.folder_written_as(path_as_written) {
            let mut reply = format!("{}/ holds:\n", self.code_roots.path_shown(&folder));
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
        let item_spans = item_spans_of(&lines, file);
        let mut reply = format!(
            "{} has {} lines and {} items\n",
            self.code_roots.path_shown(file),
            lines.len(),
            item_spans.len()
        );
        for item_span in item_spans.iter().take(MOST_OUTLINE_ITEMS) {
            let known_inside = self
                .known_in(file, Some((item_span.first_line, item_span.last_line)))
                .len();
            let _ = writeln!(
                reply,
                "{}-{}\t{}{}{}",
                item_span.first_line,
                item_span.last_line,
                " ".repeat(item_span.indentation.min(8)),
                shortened(&item_span.signature),
                if known_inside > 0 {
                    format!("\t[{known_inside} known]")
                } else {
                    String::new()
                }
            );
        }
        if item_spans.len() > MOST_OUTLINE_ITEMS {
            let _ = writeln!(
                reply,
                "[cut at {MOST_OUTLINE_ITEMS} items; ask about a name, or search inside this file]"
            );
        }
        Ok(reply)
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
            let mut known_numbers = self.known_in(file, Some((first_line, last_line)));
            self.warmest_first(&mut known_numbers);
            self.write_known(
                &mut reply,
                "Known about these lines, warmest first:",
                &known_numbers,
                KNOWN_LEADING_A_SEARCH_OR_READ,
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
        }
        Ok(reply)
    }

    fn known_in(&self, file: &Path, lines_asked: Option<(usize, usize)>) -> Vec<usize> {
        self.known_places
            .iter()
            .enumerate()
            .filter(|(_, known_place)| {
                known_place.file == file
                    && lines_asked.is_none_or(|(first_line, last_line)| {
                        known_place.overlaps(first_line, last_line)
                    })
            })
            .map(|(place_index, _)| place_index)
            .collect()
    }

    fn warmest_first(&self, known_numbers: &mut [usize]) {
        known_numbers.sort_by_key(|place_index| self.known_places[*place_index].warmth());
    }

    fn write_known(&self, reply: &mut String, heading: &str, known_numbers: &[usize], most: usize) {
        if known_numbers.is_empty() {
            return;
        }
        let _ = writeln!(reply, "{heading}");
        for place_index in known_numbers.iter().take(most) {
            self.write_known_place(reply, *place_index);
        }
        if known_numbers.len() > most {
            let _ = writeln!(
                reply,
                "  [{} more known here: {}]",
                known_numbers.len() - most,
                known_numbers[most..]
                    .iter()
                    .take(MOST_FILES_NAMED)
                    .map(|place_index| format!("K{}", place_index + 1))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }

    fn write_known_place(&self, reply: &mut String, place_index: usize) {
        let known_place = &self.known_places[place_index];
        let lines_cited = if known_place.first_line == known_place.last_line {
            known_place.first_line.to_string()
        } else {
            format!("{}-{}", known_place.first_line, known_place.last_line)
        };
        let _ = writeln!(
            reply,
            "  K{} | {} | {} | {}:{}  {}\n      {}",
            place_index + 1,
            if known_place.agents_that_reached_it == 1 {
                "1 agent".to_owned()
            } else {
                format!("{} agents", known_place.agents_that_reached_it)
            },
            known_place.standing.in_words(),
            self.code_roots.path_shown(&known_place.file),
            lines_cited,
            shortened(&known_place.line_it_rests_on),
            known_place.claim_in_one_line
        );
    }

    fn write_hits_as_lines(&self, reply: &mut String, hits: &[&SearchHit]) {
        let mut file_of_the_last_hit: Option<&Path> = None;
        for search_hit in hits {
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
    }

    fn write_hits_counted(&self, reply: &mut String, hits: &[&SearchHit]) {
        let mut hits_by_file: BTreeMap<&PathBuf, BTreeMap<&str, Vec<usize>>> = BTreeMap::new();
        for search_hit in hits {
            hits_by_file
                .entry(&search_hit.file)
                .or_default()
                .entry(search_hit.inside.as_deref().unwrap_or("top of the file"))
                .or_default()
                .push(search_hit.line_number);
        }
        let mut files_with_most_hits_first: Vec<_> = hits_by_file.into_iter().collect();
        files_with_most_hits_first.sort_by_key(|(_, hits_by_item)| {
            std::cmp::Reverse(hits_by_item.values().map(Vec::len).sum::<usize>())
        });
        for (file, hits_by_item) in files_with_most_hits_first.iter().take(MOST_FILES_NAMED) {
            let _ = writeln!(
                reply,
                "== {}: {} hits",
                self.code_roots.path_shown(file),
                hits_by_item.values().map(Vec::len).sum::<usize>()
            );
            for (item_it_sits_in, line_numbers) in
                hits_by_item.iter().take(MOST_ITEMS_NAMED_IN_A_FILE)
            {
                let _ = writeln!(
                    reply,
                    "  in {}: lines {}{}",
                    shortened(item_it_sits_in),
                    line_numbers
                        .iter()
                        .take(MOST_LINE_NUMBERS_NAMED_IN_AN_ITEM)
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    if line_numbers.len() > MOST_LINE_NUMBERS_NAMED_IN_AN_ITEM {
                        " and more"
                    } else {
                        ""
                    }
                );
            }
            if hits_by_item.len() > MOST_ITEMS_NAMED_IN_A_FILE {
                let _ = writeln!(
                    reply,
                    "  [and {} more functions]",
                    hits_by_item.len() - MOST_ITEMS_NAMED_IN_A_FILE
                );
            }
        }
        if files_with_most_hits_first.len() > MOST_FILES_NAMED {
            let _ = writeln!(
                reply,
                "[and {} more files]",
                files_with_most_hits_first.len() - MOST_FILES_NAMED
            );
        }
    }

    fn write_how_to_go_deeper(&self, reply: &mut String) {
        let _ = if self.board.is_some() {
            writeln!(
                reply,
                "Deeper: findings with K numbers for the full claims, read for the lines, search for every use."
            )
        } else {
            writeln!(reply, "Deeper: read for the lines, search for every use.")
        };
    }

    fn one_file_written_as(&self, path_as_written: &str) -> Result<&PathBuf, String> {
        let files = self.code_roots.files_written_as(path_as_written);
        match files.as_slice() {
            [] => Err(format!(
                "no file is written as {path_as_written}; outline a folder to see what it holds"
            )),
            [only_file] => Ok(only_file),
            several_files => Err(self.several_files_message(path_as_written, several_files)),
        }
    }

    fn several_files_message(&self, path_as_written: &str, files: &[&PathBuf]) -> String {
        format!(
            "{path_as_written} names {} files, so write more of the path: {}",
            files.len(),
            files
                .iter()
                .take(MOST_FILES_NAMED)
                .map(|file| self.code_roots.path_shown(file))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    fn file_or_folder_written_as(&self, path_as_written: &str) -> Result<PathBuf, String> {
        if let Some(folder) = self.code_roots.folder_written_as(path_as_written) {
            return Ok(folder);
        }
        self.one_file_written_as(path_as_written).cloned()
    }
}

fn path_and_lines_of(subject: &str) -> (&str, Option<(usize, usize)>) {
    let Some((path_as_written, lines_as_written)) = subject.rsplit_once(':') else {
        return (subject, None);
    };
    let (first_line_as_written, last_line_as_written) = lines_as_written
        .split_once('-')
        .unwrap_or((lines_as_written, lines_as_written));
    match (
        first_line_as_written.trim().parse::<usize>(),
        last_line_as_written.trim().parse::<usize>(),
    ) {
        (Ok(first_line), Ok(last_line)) if first_line <= last_line => {
            (path_as_written, Some((first_line, last_line)))
        }
        _ => (subject, None),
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

fn words_searched_for(subject: &str) -> Vec<String> {
    let mut words: Vec<String> = subject
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| word.chars().count() >= SHORTEST_WORD_SEARCHED_FOR_CHARACTERS)
        .map(str::to_lowercase)
        .collect();
    words.sort();
    words.dedup();
    words
}

fn shortened(line: &str) -> String {
    if line.chars().count() <= LONGEST_LINE_SHOWN_CHARACTERS {
        return line.to_owned();
    }
    let mut shortened: String = line.chars().take(LONGEST_LINE_SHOWN_CHARACTERS).collect();
    shortened.push_str("...");
    shortened
}
