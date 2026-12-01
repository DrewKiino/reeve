use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use crate::board_code::{lines_of, CodeRoots};
use crate::board_findings::{key_of_a_code_line, Board, Finding};

const LINES_APART_THAT_ARE_STILL_ONE_PLACE: usize = 3;
const MOST_CITED_LINES_COMPARED: usize = 6;
const SHORTEST_IDENTIFIER_CHARACTERS: usize = 5;
const LONGEST_CLAIM_IN_ONE_LINE_CHARACTERS: usize = 240;
const LIST_MARKERS: [&str; 3] = ["- ", "* ", "+ "];
const LONGEST_CITATION_OF_ONE_SPOT_LINES: usize = 12;
const SHORTEST_CLAIM_THAT_IS_A_SENTENCE: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Unchanged,
    NotChecked,
    MayHaveMoved,
    Changed,
}

pub struct KnownPlace {
    pub file: PathBuf,
    pub first_line: usize,
    pub last_line: usize,
    pub finding_indexes: Vec<usize>,
    pub agents_that_reached_it: usize,
    pub standing: Standing,
    pub line_it_rests_on: String,
    pub claim_in_one_line: String,
    pub searchable_text: String,
}

struct CitationPlaced {
    file: PathBuf,
    first_line: usize,
    last_line: usize,
    finding_index: usize,
}

struct ClaimAtAPlace {
    finding_index: usize,
    standing: Standing,
    first_line: usize,
    citations_in_its_finding: usize,
    text_characters: usize,
    last_line: usize,
    reads_as_a_fragment: bool,
}

impl CitationPlaced {
    fn cites_a_whole_stretch(&self) -> bool {
        self.last_line - self.first_line > LONGEST_CITATION_OF_ONE_SPOT_LINES
    }
}

impl Standing {
    pub fn in_words(self) -> &'static str {
        match self {
            Standing::Unchanged => "text unchanged",
            Standing::NotChecked => "not checked",
            Standing::MayHaveMoved => "line may have moved",
            Standing::Changed => "text changed since",
        }
    }
}

impl KnownPlace {
    pub fn warmth(&self) -> (Standing, Reverse<usize>, Reverse<usize>) {
        (
            self.standing,
            Reverse(self.agents_that_reached_it),
            Reverse(self.finding_indexes.len()),
        )
    }

    pub fn overlaps(&self, first_line: usize, last_line: usize) -> bool {
        self.first_line <= last_line && self.last_line >= first_line
    }

    pub fn what_a_reply_shows(&self) -> String {
        format!("{} {}", self.line_it_rests_on, self.claim_in_one_line).to_lowercase()
    }
}

pub fn known_places(board: &Board, code_roots: &CodeRoots) -> Vec<KnownPlace> {
    let mut lines_by_file: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut citations_placed: Vec<CitationPlaced> = Vec::new();
    for (finding_index, finding) in board.findings.iter().enumerate() {
        for citation in finding.citations.iter() {
            let files_cited = code_roots.files_written_as(&citation.file_as_written);
            let [only_file] = files_cited.as_slice() else {
                continue;
            };
            let lines = lines_by_file
                .entry((*only_file).clone())
                .or_insert_with(|| lines_of(only_file).unwrap_or_default());
            if citation.first_line > lines.len() {
                continue;
            }
            citations_placed.push(CitationPlaced {
                file: (*only_file).clone(),
                first_line: citation.first_line,
                last_line: citation.last_line.min(lines.len()),
                finding_index,
            });
        }
    }
    citations_placed.sort_by(|earlier, later| {
        (
            &earlier.file,
            earlier.cites_a_whole_stretch(),
            earlier.first_line,
            earlier.last_line,
        )
            .cmp(&(
                &later.file,
                later.cites_a_whole_stretch(),
                later.first_line,
                later.last_line,
            ))
    });

    let mut citations_by_place: Vec<Vec<CitationPlaced>> = Vec::new();
    for citation_placed in citations_placed {
        let joins_the_open_place = citations_by_place.last().is_some_and(|open_place| {
            let first_citation = &open_place[0];
            first_citation.file == citation_placed.file
                && citation_placed.first_line
                    <= first_citation.first_line + LINES_APART_THAT_ARE_STILL_ONE_PLACE
                && citation_placed.last_line.abs_diff(first_citation.last_line)
                    <= LINES_APART_THAT_ARE_STILL_ONE_PLACE
        });
        match citations_by_place.last_mut() {
            Some(open_place) if joins_the_open_place => open_place.push(citation_placed),
            _ => citations_by_place.push(vec![citation_placed]),
        }
    }

    citations_by_place
        .into_iter()
        .filter_map(|citations_at_the_place| {
            let lines = lines_by_file.get(&citations_at_the_place[0].file)?;
            let claims: Vec<ClaimAtAPlace> = citations_at_the_place
                .iter()
                .map(|citation_placed| {
                    let finding = &board.findings[citation_placed.finding_index];
                    ClaimAtAPlace {
                        finding_index: citation_placed.finding_index,
                        standing: standing_of(
                            finding,
                            &board.agents[finding.agent_index].keys_of_lines_read,
                            &lines[citation_placed.first_line - 1..citation_placed.last_line],
                        ),
                        first_line: citation_placed.first_line,
                        last_line: citation_placed.last_line,
                        reads_as_a_fragment: finding.text.starts_with('|')
                            || finding.text.chars().count() < SHORTEST_CLAIM_THAT_IS_A_SENTENCE,
                        citations_in_its_finding: finding.citations.len(),
                        text_characters: finding.text.chars().count(),
                    }
                })
                .collect();
            let clearest_claim = claims.iter().min_by_key(|claim| {
                (
                    claim.standing,
                    claim.reads_as_a_fragment,
                    claim.citations_in_its_finding,
                    claim.text_characters,
                )
            })?;
            let line_it_rests_on = lines[clearest_claim.first_line - 1..clearest_claim.last_line]
                .iter()
                .find(|line| key_of_a_code_line(line).is_some())
                .unwrap_or(&lines[clearest_claim.first_line - 1])
                .trim()
                .to_owned();
            let finding_indexes: Vec<usize> = claims
                .iter()
                .map(|claim| claim.finding_index)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let agents_that_reached_it = finding_indexes
                .iter()
                .map(|finding_index| board.findings[*finding_index].agent_index)
                .collect::<BTreeSet<_>>()
                .len();
            Some(KnownPlace {
                file: citations_at_the_place[0].file.clone(),
                first_line: citations_at_the_place
                    .iter()
                    .map(|citation_placed| citation_placed.first_line)
                    .min()?,
                last_line: citations_at_the_place
                    .iter()
                    .map(|citation_placed| citation_placed.last_line)
                    .max()?,
                agents_that_reached_it,
                standing: clearest_claim.standing,
                line_it_rests_on,
                claim_in_one_line: claim_in_one_line(
                    &board.findings[clearest_claim.finding_index].text,
                ),
                searchable_text: finding_indexes
                    .iter()
                    .map(|finding_index| board.findings[*finding_index].text.to_lowercase())
                    .collect::<Vec<_>>()
                    .join(" "),
                finding_indexes,
            })
        })
        .collect()
}

fn standing_of(
    finding: &Finding,
    keys_of_lines_the_agent_read: &BTreeSet<u64>,
    cited_lines: &[String],
) -> Standing {
    let cited_lines = &cited_lines[..cited_lines.len().min(MOST_CITED_LINES_COMPARED)];
    let keys_of_cited_lines: Vec<u64> = cited_lines
        .iter()
        .filter_map(|line| key_of_a_code_line(line))
        .collect();
    if keys_of_cited_lines.is_empty() {
        return Standing::NotChecked;
    }
    let cited_lines_the_agent_read = keys_of_cited_lines
        .iter()
        .filter(|key| keys_of_lines_the_agent_read.contains(key))
        .count();
    if cited_lines_the_agent_read == 0 {
        return Standing::Changed;
    }
    if cited_lines_the_agent_read * 2 < keys_of_cited_lines.len() {
        return Standing::MayHaveMoved;
    }
    let identifiers_in_the_claim = identifiers_in(&finding.text);
    let the_lines_name_what_the_claim_names = identifiers_in_the_claim.is_empty()
        || identifiers_in_the_claim
            .iter()
            .any(|identifier| cited_lines.iter().any(|line| line.contains(identifier)));
    if the_lines_name_what_the_claim_names {
        Standing::Unchanged
    } else {
        Standing::MayHaveMoved
    }
}

fn identifiers_in(text: &str) -> Vec<&str> {
    text.split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| {
            word.chars().count() >= SHORTEST_IDENTIFIER_CHARACTERS
                && (word.contains('_') || word.chars().skip(1).any(char::is_uppercase))
        })
        .collect()
}

fn claim_in_one_line(finding_text: &str) -> String {
    let mut claim = finding_text.trim();
    for list_marker in LIST_MARKERS {
        claim = claim.strip_prefix(list_marker).unwrap_or(claim);
    }
    let after_a_number = claim.trim_start_matches(|character: char| character.is_ascii_digit());
    if after_a_number.len() < claim.len() {
        claim = after_a_number
            .strip_prefix(". ")
            .or_else(|| after_a_number.strip_prefix(") "))
            .unwrap_or(claim);
    }
    let on_one_line = claim
        .replace("**", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if on_one_line.chars().count() <= LONGEST_CLAIM_IN_ONE_LINE_CHARACTERS {
        return on_one_line;
    }
    let mut shortened: String = on_one_line
        .chars()
        .take(LONGEST_CLAIM_IN_ONE_LINE_CHARACTERS)
        .collect();
    shortened.push_str("...");
    shortened
}
