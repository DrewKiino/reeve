use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

const FOLDERS_NEVER_READ: [&str; 6] = [
    ".git",
    "target",
    "node_modules",
    ".build",
    "dist",
    "DerivedData",
];
const LARGEST_FILE_READ_BYTES: u64 = 2 * 1024 * 1024;
const BYTES_CHECKED_FOR_BINARY_CONTENT: usize = 1024;
const WHERE_A_CODE_ITEM_STARTS: &str = r#"^\s*(?:(?:pub(?:\([^)]*\))?\s+)?(?:(?:default|const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*(?:fn|struct|enum|trait|impl|mod|type|union)\b|macro_rules!|(?:async\s+)?def\s|class\s|<%def\b|(?:export\s+)?(?:async\s+)?function\b|[A-Za-z_][A-Za-z0-9_]*\(\)\s*\{)"#;
const EXTENSION_WHOSE_ITEMS_ARE_TABLES: &str = "toml";
const EXTENSION_WHOSE_ITEMS_ARE_HEADINGS: &str = "md";
const NAME_OF_A_CODE_ITEM: &str =
    r"\b(?:fn|struct|enum|trait|mod|type|union|def|class|function)\s+([A-Za-z_][A-Za-z0-9_]*)";
const EXTENSIONS_WHOSE_ITEMS_ARE_DEFINITIONS: [&str; 6] = ["rs", "py", "js", "ts", "sh", "mako"];
const SHORTEST_DEFINITION_NAME_CHARACTERS: usize = 3;

pub struct CodeRoots {
    roots: Vec<PathBuf>,
    files: Vec<PathBuf>,
    files_by_name: HashMap<String, Vec<usize>>,
    definitions_by_name: HashMap<String, Vec<Definition>>,
}

pub struct Definition {
    pub file: PathBuf,
    pub first_line: usize,
    pub last_line: usize,
    pub signature: String,
}

pub struct ItemSpan {
    pub first_line: usize,
    pub last_line: usize,
    pub indentation: usize,
    pub signature: String,
}

pub struct OutlineItem {
    pub line_number: usize,
    pub indentation: usize,
    pub signature: String,
}

pub struct SearchHit {
    pub file: PathBuf,
    pub line_number: usize,
    pub line: String,
    pub inside: Option<String>,
}

pub struct SearchOutcome {
    pub hits: Vec<SearchHit>,
    pub hits_left_out: usize,
    pub files_with_hits: usize,
}

pub struct FolderEntry {
    pub name: String,
    pub is_folder: bool,
    pub lines_or_files: usize,
}

impl CodeRoots {
    pub fn open(requested_roots: &[PathBuf]) -> Result<CodeRoots, String> {
        let mut roots = Vec::new();
        let mut files = Vec::new();
        for requested_root in requested_roots {
            let root = fs::canonicalize(requested_root)
                .map_err(|error| format!("{} cannot be read: {error}", requested_root.display()))?;
            collect_files_in_folder(&root, &mut files);
            roots.push(root);
        }
        files.sort();
        let mut files_by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (file_index, file) in files.iter().enumerate() {
            if let Some(file_name) = file.file_name().and_then(|name| name.to_str()) {
                files_by_name
                    .entry(file_name.to_owned())
                    .or_default()
                    .push(file_index);
            }
        }
        let name_of_a_code_item =
            Regex::new(NAME_OF_A_CODE_ITEM).expect("the item name pattern compiles");
        let mut definitions_by_name: HashMap<String, Vec<Definition>> = HashMap::new();
        for file in files.iter() {
            let holds_definitions = file
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    EXTENSIONS_WHOSE_ITEMS_ARE_DEFINITIONS.contains(&extension)
                });
            if !holds_definitions {
                continue;
            }
            let Ok(lines) = lines_of(file) else {
                continue;
            };
            for item_span in item_spans_of(&lines, file) {
                let Some(item_name) = name_of_a_code_item
                    .captures(&item_span.signature)
                    .and_then(|captures| captures.get(1))
                else {
                    continue;
                };
                if item_name.as_str().len() < SHORTEST_DEFINITION_NAME_CHARACTERS {
                    continue;
                }
                definitions_by_name
                    .entry(item_name.as_str().to_owned())
                    .or_default()
                    .push(Definition {
                        file: file.clone(),
                        first_line: item_span.first_line,
                        last_line: item_span.last_line,
                        signature: item_span.signature,
                    });
            }
        }
        Ok(CodeRoots {
            roots,
            files,
            files_by_name,
            definitions_by_name,
        })
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn definitions_named(&self, name: &str) -> &[Definition] {
        self.definitions_by_name
            .get(name)
            .map_or(&[], |definitions| definitions.as_slice())
    }

    pub fn definition_count(&self) -> usize {
        self.definitions_by_name.values().map(Vec::len).sum()
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn path_shown(&self, file_or_folder: &Path) -> String {
        self.roots
            .iter()
            .find_map(|root| file_or_folder.strip_prefix(root).ok())
            .map(|path_under_root| path_under_root.display().to_string())
            .filter(|path_under_root| !path_under_root.is_empty())
            .unwrap_or_else(|| file_or_folder.display().to_string())
    }

    pub fn files_written_as(&self, path_as_written: &str) -> Vec<&PathBuf> {
        let parts: Vec<&str> = path_as_written
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let Some(file_name) = parts.last() else {
            return Vec::new();
        };
        let Some(files_with_that_name) = self.files_by_name.get(*file_name) else {
            return Vec::new();
        };
        for parts_dropped_from_the_front in 0..parts.len() {
            let path_end = format!("/{}", parts[parts_dropped_from_the_front..].join("/"));
            let files_ending_that_way: Vec<&PathBuf> = files_with_that_name
                .iter()
                .map(|file_index| &self.files[*file_index])
                .filter(|file| file.to_string_lossy().ends_with(&path_end))
                .collect();
            if !files_ending_that_way.is_empty() {
                return files_ending_that_way;
            }
        }
        Vec::new()
    }

    pub fn folder_written_as(&self, path_as_written: &str) -> Option<PathBuf> {
        let written_path = Path::new(path_as_written);
        if written_path.is_absolute() {
            let folder = fs::canonicalize(written_path).ok()?;
            let is_under_a_root = self.roots.iter().any(|root| folder.starts_with(root));
            return (is_under_a_root && folder.is_dir()).then_some(folder);
        }
        self.roots
            .iter()
            .map(|root| root.join(written_path))
            .find(|folder| folder.is_dir())
    }

    pub fn entries_of(&self, folder: &Path) -> Vec<FolderEntry> {
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut folder_entries: Vec<FolderEntry> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_str()?.to_owned();
                let entry_path = entry.path();
                if entry_path.is_dir() {
                    if FOLDERS_NEVER_READ.contains(&name.as_str()) {
                        return None;
                    }
                    let files_inside = self
                        .files
                        .iter()
                        .filter(|file| file.starts_with(&entry_path))
                        .count();
                    return Some(FolderEntry {
                        name,
                        is_folder: true,
                        lines_or_files: files_inside,
                    });
                }
                let line_count = lines_of(&entry_path).map_or(0, |lines| lines.len());
                Some(FolderEntry {
                    name,
                    is_folder: false,
                    lines_or_files: line_count,
                })
            })
            .collect();
        folder_entries.sort_by(|earlier, later| earlier.name.cmp(&later.name));
        folder_entries
    }

    pub fn search(
        &self,
        pattern: &Regex,
        under: Option<&Path>,
        file_name_contains: Option<&str>,
        most_hits: usize,
    ) -> SearchOutcome {
        let mut search_outcome = SearchOutcome {
            hits: Vec::new(),
            hits_left_out: 0,
            files_with_hits: 0,
        };
        for file in self.files.iter() {
            if under.is_some_and(|under| !file.starts_with(under)) {
                continue;
            }
            let file_name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if file_name_contains.is_some_and(|wanted| !file_name.contains(wanted)) {
                continue;
            }
            let Ok(lines) = lines_of(file) else {
                continue;
            };
            let matching_lines: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| pattern.is_match(line))
                .map(|(line_index, _)| line_index)
                .collect();
            if matching_lines.is_empty() {
                continue;
            }
            search_outcome.files_with_hits += 1;
            let outline_items = outline_of(&lines, file);
            for line_index in matching_lines {
                if search_outcome.hits.len() >= most_hits {
                    search_outcome.hits_left_out += 1;
                    continue;
                }
                let line = &lines[line_index];
                search_outcome.hits.push(SearchHit {
                    file: file.clone(),
                    line_number: line_index + 1,
                    inside: item_holding(&outline_items, line_index + 1, indentation_of(line))
                        .map(|outline_item| outline_item.signature.clone()),
                    line: line.trim().to_owned(),
                });
            }
        }
        search_outcome
    }
}

pub fn lines_of(file: &Path) -> Result<Vec<String>, String> {
    let file_size = fs::metadata(file)
        .map_err(|error| format!("{} cannot be read: {error}", file.display()))?
        .len();
    if file_size > LARGEST_FILE_READ_BYTES {
        return Err(format!(
            "{} is larger than {LARGEST_FILE_READ_BYTES} bytes, so it is not read",
            file.display()
        ));
    }
    let file_bytes =
        fs::read(file).map_err(|error| format!("{} cannot be read: {error}", file.display()))?;
    let holds_binary_content = file_bytes
        .iter()
        .take(BYTES_CHECKED_FOR_BINARY_CONTENT)
        .any(|byte| *byte == 0);
    if holds_binary_content {
        return Err(format!("{} is not text", file.display()));
    }
    Ok(String::from_utf8_lossy(&file_bytes)
        .lines()
        .map(str::to_owned)
        .collect())
}

pub fn outline_of(lines: &[String], file: &Path) -> Vec<OutlineItem> {
    let extension = file
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    let where_a_code_item_starts = WHERE_A_CODE_ITEM_STARTS_COMPILED
        .get_or_init(|| Regex::new(WHERE_A_CODE_ITEM_STARTS).expect("the item pattern compiles"));
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| match extension {
            EXTENSION_WHOSE_ITEMS_ARE_TABLES => line.starts_with('['),
            EXTENSION_WHOSE_ITEMS_ARE_HEADINGS => line.starts_with('#'),
            _ => where_a_code_item_starts.is_match(line),
        })
        .map(|(line_index, line)| OutlineItem {
            line_number: line_index + 1,
            indentation: indentation_of(line),
            signature: line.trim().trim_end_matches('{').trim_end().to_owned(),
        })
        .collect()
}

pub fn item_spans_of(lines: &[String], file: &Path) -> Vec<ItemSpan> {
    let outline_items = outline_of(lines, file);
    outline_items
        .iter()
        .enumerate()
        .map(|(item_index, outline_item)| {
            let line_before_the_next_item_at_this_depth = outline_items[item_index + 1..]
                .iter()
                .find(|later_item| later_item.indentation <= outline_item.indentation)
                .map_or(lines.len(), |later_item| later_item.line_number - 1);
            ItemSpan {
                first_line: outline_item.line_number,
                last_line: line_before_the_next_item_at_this_depth.max(outline_item.line_number),
                indentation: outline_item.indentation,
                signature: outline_item.signature.clone(),
            }
        })
        .collect()
}

static WHERE_A_CODE_ITEM_STARTS_COMPILED: OnceLock<Regex> = OnceLock::new();

fn item_holding(
    outline_items: &[OutlineItem],
    line_number: usize,
    indentation: usize,
) -> Option<&OutlineItem> {
    outline_items.iter().rev().find(|outline_item| {
        outline_item.line_number < line_number && outline_item.indentation < indentation
    })
}

fn indentation_of(line: &str) -> usize {
    line.chars()
        .take_while(|character| character.is_whitespace())
        .map(|character| if character == '\t' { 4 } else { 1 })
        .sum()
}

fn collect_files_in_folder(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let entry_path = entry.path();
        let Ok(entry_type) = entry.file_type() else {
            continue;
        };
        if entry_type.is_dir() {
            let is_never_read = entry
                .file_name()
                .to_str()
                .is_some_and(|name| FOLDERS_NEVER_READ.contains(&name));
            if !is_never_read {
                collect_files_in_folder(&entry_path, files);
            }
        } else if entry_type.is_file() {
            files.push(entry_path);
        }
    }
}
