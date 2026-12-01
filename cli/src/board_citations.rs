use serde::{Deserialize, Serialize};

const EXTENSIONS_OF_FILES_A_REPORT_CITES: [&str; 22] = [
    "rs", "py", "toml", "md", "sh", "mako", "js", "ts", "css", "html", "json", "yml", "yaml",
    "txt", "swift", "c", "h", "wgsl", "metal", "lock", "plist", "sql",
];
const CHARACTERS_THAT_OPEN_A_BARE_LINE_NUMBER: [char; 2] = ['`', '('];

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Citation {
    pub file_as_written: String,
    pub first_line: usize,
    pub last_line: usize,
}

struct LineRange {
    first_line: usize,
    last_line: usize,
    ends_at: usize,
}

pub fn citations_in(text: &str) -> Vec<Citation> {
    let characters: Vec<char> = text.chars().collect();
    let mut citations: Vec<Citation> = Vec::new();
    let mut position = 0;
    while position < characters.len() {
        let Some(cited_file) = file_cited_at_a_colon(&characters, position, &citations) else {
            position += 1;
            continue;
        };
        let Some(first_range) = line_range_at(&characters, position + 1) else {
            position += 1;
            continue;
        };
        let mut ends_at = first_range.ends_at;
        push_citation(&mut citations, &cited_file, &first_range);
        while let Some(next_range) = line_range_after_a_comma(&characters, ends_at) {
            ends_at = next_range.ends_at;
            push_citation(&mut citations, &cited_file, &next_range);
        }
        position = ends_at;
    }
    citations
}

fn push_citation(citations: &mut Vec<Citation>, cited_file: &str, line_range: &LineRange) {
    let citation = Citation {
        file_as_written: cited_file.to_owned(),
        first_line: line_range.first_line,
        last_line: line_range.last_line,
    };
    if !citations.contains(&citation) {
        citations.push(citation);
    }
}

fn file_cited_at_a_colon(
    characters: &[char],
    colon_position: usize,
    citations_so_far: &[Citation],
) -> Option<String> {
    if characters[colon_position] != ':' {
        return None;
    }
    if !characters
        .get(colon_position + 1)
        .is_some_and(char::is_ascii_digit)
    {
        return None;
    }
    if let Some(file_name) = file_named_before(characters, colon_position) {
        return Some(file_name);
    }
    let opens_a_bare_line_number = colon_position > 0
        && CHARACTERS_THAT_OPEN_A_BARE_LINE_NUMBER.contains(&characters[colon_position - 1]);
    if opens_a_bare_line_number {
        return citations_so_far
            .last()
            .map(|citation| citation.file_as_written.clone());
    }
    None
}

fn file_named_before(characters: &[char], colon_position: usize) -> Option<String> {
    let mut name_end = colon_position;
    if name_end > 0 && characters[name_end - 1] == '`' {
        name_end -= 1;
    }
    let mut name_start = name_end;
    while name_start > 0 && is_part_of_a_path(characters[name_start - 1]) {
        name_start -= 1;
    }
    let file_name: String = characters[name_start..name_end].iter().collect();
    let file_name = file_name.trim_start_matches("./");
    let (stem, extension) = file_name.rsplit_once('.')?;
    let names_a_file = !stem.is_empty()
        && !stem.ends_with('/')
        && EXTENSIONS_OF_FILES_A_REPORT_CITES.contains(&extension);
    names_a_file.then(|| file_name.to_owned())
}

fn is_part_of_a_path(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '/' | '-')
}

fn line_range_at(characters: &[char], start: usize) -> Option<LineRange> {
    let (first_line, after_first_line) = number_at(characters, start)?;
    if first_line == 0 {
        return None;
    }
    let joins_a_range = matches!(characters.get(after_first_line), Some('-' | '–'));
    if joins_a_range {
        if let Some((last_line, after_last_line)) = number_at(characters, after_first_line + 1) {
            if last_line >= first_line {
                return Some(LineRange {
                    first_line,
                    last_line,
                    ends_at: after_last_line,
                });
            }
        }
    }
    Some(LineRange {
        first_line,
        last_line: first_line,
        ends_at: after_first_line,
    })
}

fn line_range_after_a_comma(characters: &[char], start: usize) -> Option<LineRange> {
    if characters.get(start) != Some(&',') || characters.get(start + 1) != Some(&' ') {
        return None;
    }
    let line_range = line_range_at(characters, start + 2)?;
    let after_the_range = characters.get(line_range.ends_at).copied();
    let a_word_follows = after_the_range == Some(' ')
        && characters
            .get(line_range.ends_at + 1)
            .is_some_and(|character| character.is_alphabetic());
    let reads_as_a_quantity = a_word_follows
        || after_the_range.is_some_and(|character| {
            character.is_alphanumeric() || matches!(character, '.' | '%' | ':' | '/')
        });
    (!reads_as_a_quantity).then_some(line_range)
}

fn number_at(characters: &[char], start: usize) -> Option<(usize, usize)> {
    let mut end = start;
    while characters.get(end).is_some_and(char::is_ascii_digit) {
        end += 1;
    }
    if end == start {
        return None;
    }
    let digits: String = characters[start..end].iter().collect();
    digits.parse().ok().map(|number| (number, end))
}
