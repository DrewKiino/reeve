use std::fs::File;
use std::io::{BufRead, BufReader, Read};

use crate::common::database::Database;
use crate::common::raw_lines::LineDecompressor;
use crate::common::secrets::without_secrets;

const LINE_END: u8 = b'\n';

#[derive(Default)]
pub struct VerificationResult {
    pub transcripts_compared: u64,
    pub transcripts_no_longer_on_disk: u64,
    pub lines_the_same: u64,
    pub lines_with_a_secret_removed: u64,
    pub lines_that_differ: u64,
    pub first_differences: Vec<String>,
}

pub fn verify_raw_lines(database: &Database) -> Result<VerificationResult, String> {
    const DIFFERENCES_NAMED: usize = 10;
    let mut check = VerificationResult::default();
    let line_decompressor = LineDecompressor::default();
    let bytes_read = database.bytes_read_by_path()?;
    for (transcript_file_id, transcript_file) in database.stored_transcript_files()? {
        let path = transcript_file.path.display().to_string();
        let Ok(file) = File::open(&transcript_file.path) else {
            check.transcripts_no_longer_on_disk += 1;
            continue;
        };
        check.transcripts_compared += 1;
        let length_when_the_check_began = bytes_read.get(&path).copied().unwrap_or(0);
        let mut stored_records = database.records_by_byte_offset(transcript_file_id)?;
        stored_records.retain(|byte_offset, _| *byte_offset < length_when_the_check_began);
        let mut lines_met = 0;
        let mut byte_offset = 0_u64;
        let mut reader = BufReader::new(file.take(length_when_the_check_began));
        let mut line = Vec::new();
        loop {
            line.clear();
            let line_bytes = reader
                .read_until(LINE_END, &mut line)
                .map_err(|error| format!("{path} cannot be read: {error}"))?;
            if line.pop() != Some(LINE_END) {
                break;
            }
            let expected = without_secrets(&line);
            let rebuilt = match stored_records.get(&byte_offset) {
                Some(record_id) => {
                    line_decompressor.line_of_a_record(database.connection(), *record_id)?
                }
                None => None,
            };
            if rebuilt.as_deref() == Some(expected.as_ref()) {
                check.lines_the_same += 1;
                check.lines_with_a_secret_removed += u64::from(expected.as_ref() != line);
            } else {
                check.lines_that_differ += 1;
                if check.first_differences.len() < DIFFERENCES_NAMED {
                    check
                        .first_differences
                        .push(format!("{path} at byte {byte_offset}"));
                }
            }
            lines_met += 1;
            byte_offset += line_bytes as u64;
        }
        check.lines_that_differ += (stored_records.len() as u64).saturating_sub(lines_met);
    }
    Ok(check)
}
