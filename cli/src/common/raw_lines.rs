use std::cell::RefCell;
use std::collections::hash_map::{Entry, HashMap};

use rusqlite::{params, Connection, OptionalExtension};
use zstd::bulk::{Compressor, Decompressor};

use crate::common::line_parts::{put_long_strings_back, take_long_strings_out};

const COMPRESSION_LEVEL: i32 = 3;
const DIGEST_BYTES: usize = 16;
const MAX_DECOMPRESSED_BYTES: usize = 1 << 30;
const DICTIONARY_BYTES: usize = 112 * 1024;
const MIN_DICTIONARY_SAMPLES: usize = 2_000;
const MAX_SAMPLE_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy)]
enum PieceKind {
    Skeleton,
    Part,
}

impl PieceKind {
    const ALL: [PieceKind; 2] = [PieceKind::Skeleton, PieceKind::Part];

    fn stored_name(self) -> &'static str {
        match self {
            PieceKind::Skeleton => "skeleton",
            PieceKind::Part => "part",
        }
    }
}

pub struct StoredLine {
    pub record_id: i64,
    pub already_exists: bool,
}

pub struct NewLine<'line> {
    pub transcript_file_id: i64,
    pub byte_offset: u64,
    pub session_id: &'line str,
    pub agent_id: &'line str,
    pub record_type: Option<&'line str>,
    pub at_ms: Option<i64>,
    pub line: &'line [u8],
}

pub struct LineCompressor {
    compressors: [Compressor<'static>; 2],
}

impl LineCompressor {
    pub fn new(connection: &Connection) -> Result<LineCompressor, String> {
        Ok(LineCompressor {
            compressors: [
                compressor_for(connection, PieceKind::Skeleton)?,
                compressor_for(connection, PieceKind::Part)?,
            ],
        })
    }

    fn compress(&mut self, kind: PieceKind, piece: &[u8]) -> Result<Vec<u8>, String> {
        self.compressors[kind as usize]
            .compress(piece)
            .map_err(|error| format!("a transcript line cannot be compressed: {error}"))
    }

    pub fn store_line(
        &mut self,
        connection: &Connection,
        new_line: &NewLine,
    ) -> Result<StoredLine, String> {
        let mut hasher = blake3::Hasher::new();
        hasher.update(new_line.session_id.as_bytes());
        hasher.update(&[0]);
        hasher.update(new_line.agent_id.as_bytes());
        hasher.update(&[0]);
        hasher.update(new_line.line);
        let digest = &hasher.finalize().as_bytes()[..DIGEST_BYTES].to_vec();
        let existing_record_id: Option<i64> = connection
            .prepare_cached("SELECT record_id FROM record WHERE digest = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![digest], |row| row.get(0))
                    .optional()
            })
            .map_err(describe_failure)?;
        let record_id = match existing_record_id {
            Some(record_id) => record_id,
            None => {
                let skeleton =
                    take_long_strings_out(new_line.line, |part| self.store_part(connection, part))?;
                let packed = self.compress(PieceKind::Skeleton, &skeleton)?;
                connection
                    .prepare_cached(
                        "INSERT INTO record (digest, session_id, agent_id, record_type, at_ms, packed_skeleton)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    )
                    .and_then(|mut statement| {
                        statement.insert(params![
                            digest,
                            new_line.session_id,
                            new_line.agent_id,
                            new_line.record_type,
                            new_line.at_ms,
                            packed
                        ])
                    })
                    .map_err(describe_failure)?
            }
        };
        connection
            .prepare_cached(
                "INSERT INTO transcript_line (transcript_file_id, byte_offset, record_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT(transcript_file_id, byte_offset) DO UPDATE SET record_id = excluded.record_id",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    new_line.transcript_file_id,
                    new_line.byte_offset as i64,
                    record_id
                ])
            })
            .map_err(describe_failure)?;
        Ok(StoredLine {
            record_id,
            already_exists: existing_record_id.is_some(),
        })
    }

    fn store_part(&mut self, connection: &Connection, part: &[u8]) -> Result<i64, String> {
        let digest = &blake3::hash(part).as_bytes()[..DIGEST_BYTES].to_vec();
        let part_id: Option<i64> = connection
            .prepare_cached("SELECT part_id FROM line_part WHERE digest = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![digest], |row| row.get(0))
                    .optional()
            })
            .map_err(describe_failure)?;
        if let Some(part_id) = part_id {
            return Ok(part_id);
        }
        let packed = self.compress(PieceKind::Part, part)?;
        connection
            .prepare_cached("INSERT INTO line_part (digest, packed) VALUES (?1, ?2)")
            .and_then(|mut statement| statement.insert(params![digest, packed]))
            .map_err(describe_failure)
    }
}

#[derive(Default)]
pub struct LineDecompressor {
    decompressors: RefCell<HashMap<u32, Decompressor<'static>>>,
}

impl LineDecompressor {
    pub fn line_of_a_record(
        &self,
        connection: &Connection,
        record_id: i64,
    ) -> Result<Option<Vec<u8>>, String> {
        let packed_skeleton: Option<Vec<u8>> = connection
            .prepare_cached("SELECT packed_skeleton FROM record WHERE record_id = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![record_id], |row| row.get(0))
                    .optional()
            })
            .map_err(describe_failure)?;
        packed_skeleton
            .map(|packed_skeleton| {
                put_long_strings_back(&self.decompress(connection, &packed_skeleton)?, |part_id| {
                    let packed: Vec<u8> = connection
                        .prepare_cached("SELECT packed FROM line_part WHERE part_id = ?1")
                        .and_then(|mut statement| {
                            statement.query_row(params![part_id], |row| row.get(0))
                        })
                        .map_err(describe_failure)?;
                    self.decompress(connection, &packed)
                })
            })
            .transpose()
    }

    fn decompress(&self, connection: &Connection, packed: &[u8]) -> Result<Vec<u8>, String> {
        let dictionary_id =
            zstd::zstd_safe::get_dict_id_from_frame(packed).map_or(0, |id| id.get());
        let mut decompressors = self.decompressors.borrow_mut();
        let decompressor = match decompressors.entry(dictionary_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unknown) => {
                let dictionary: Vec<u8> = if dictionary_id == 0 {
                    Vec::new()
                } else {
                    connection
                        .query_row(
                            "SELECT dictionary FROM line_dictionary WHERE dictionary_id = ?1",
                            params![dictionary_id],
                            |row| row.get(0),
                        )
                        .map_err(describe_failure)?
                };
                unknown.insert(
                    Decompressor::with_dictionary(&dictionary)
                        .map_err(describe_decompression_failure)?,
                )
            }
        };
        let decompressed_bytes = zstd::zstd_safe::get_frame_content_size(packed)
            .ok()
            .flatten()
            .and_then(|bytes| usize::try_from(bytes).ok())
            .filter(|bytes| *bytes <= MAX_DECOMPRESSED_BYTES)
            .ok_or("a stored piece has no decompressed size")?;
        decompressor
            .decompress(packed, decompressed_bytes)
            .map_err(describe_decompression_failure)
    }
}

pub fn has_a_dictionary(connection: &Connection) -> Result<bool, String> {
    connection
        .query_row("SELECT EXISTS (SELECT 1 FROM line_dictionary)", [], |row| {
            row.get(0)
        })
        .map_err(describe_failure)
}

pub fn train_dictionaries(
    connection: &Connection,
    sample_lines: impl Iterator<Item = Vec<u8>>,
) -> Result<bool, String> {
    let mut samples: [Vec<Vec<u8>>; 2] = [Vec::new(), Vec::new()];
    for line in sample_lines {
        let mut parts = Vec::new();
        let skeleton = take_long_strings_out(&line, |part| {
            parts.push(part.to_vec());
            Ok(parts.len() as i64)
        })?;
        for (kind, sample) in std::iter::once((PieceKind::Skeleton, skeleton))
            .chain(parts.into_iter().map(|part| (PieceKind::Part, part)))
        {
            if sample.len() <= MAX_SAMPLE_BYTES {
                samples[kind as usize].push(sample);
            }
        }
    }
    if samples
        .iter()
        .any(|kind| kind.len() < MIN_DICTIONARY_SAMPLES)
    {
        return Ok(false);
    }
    for kind in PieceKind::ALL {
        let dictionary = zstd::dict::from_samples(&samples[kind as usize], DICTIONARY_BYTES)
            .map_err(|error| format!("a line dictionary cannot be trained: {error}"))?;
        let dictionary_id = zstd::zstd_safe::get_dict_id_from_dict(&dictionary)
            .map(|id| id.get())
            .ok_or("a trained line dictionary has no id")?;
        connection
            .execute(
                "INSERT INTO line_dictionary (dictionary_id, piece_kind, dictionary) VALUES (?1, ?2, ?3)",
                params![dictionary_id, kind.stored_name(), dictionary],
            )
            .map_err(describe_failure)?;
    }
    Ok(true)
}

fn compressor_for(connection: &Connection, kind: PieceKind) -> Result<Compressor<'static>, String> {
    let dictionary: Vec<u8> = connection
        .query_row(
            "SELECT dictionary FROM line_dictionary WHERE piece_kind = ?1 ORDER BY rowid DESC LIMIT 1",
            params![kind.stored_name()],
            |row| row.get(0),
        )
        .optional()
        .map_err(describe_failure)?
        .unwrap_or_default();
    Compressor::with_dictionary(COMPRESSION_LEVEL, &dictionary)
        .map_err(|error| format!("a line dictionary cannot be used: {error}"))
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the database failed while storing transcript lines: {error}")
}

fn describe_decompression_failure(error: std::io::Error) -> String {
    format!("a stored line cannot be decompressed: {error}")
}
