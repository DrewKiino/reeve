use std::borrow::Cow;

use serde::Deserialize;
use serde_json::value::RawValue;

const IMAGE_PART: &str = "image";
const LONGEST_EDGE_BEFORE_SCALING: f64 = 1568.0;
const MOST_PIXELS_BEFORE_SCALING: f64 = 1_150_000.0;
const PIXELS_PER_IMAGE_TOKEN: f64 = 750.0;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_HEADER_CHUNK: &[u8] = b"IHDR";
const GIF_SIGNATURES: [&[u8]; 2] = [b"GIF87a", b"GIF89a"];
const RIFF_SIGNATURE: &[u8] = b"RIFF";
const WEBP_SIGNATURE: &[u8] = b"WEBP";
const WEBP_LOSSY_CHUNK: &[u8] = b"VP8 ";
const WEBP_LOSSLESS_CHUNK: &[u8] = b"VP8L";
const WEBP_EXTENDED_CHUNK: &[u8] = b"VP8X";
const WEBP_LOSSY_FRAME_START: &[u8] = &[0x9d, 0x01, 0x2a];
const WEBP_LOSSLESS_SIGNATURE: u8 = 0x2f;
const WEBP_FOURTEEN_BIT_EDGE: u32 = 0x3fff;
const JPEG_START_OF_IMAGE: &[u8] = &[0xff, 0xd8];
const JPEG_MARKER_START: u8 = 0xff;
const JPEG_MARKERS_WITHOUT_A_LENGTH: [u8; 10] =
    [0x01, 0xd0, 0xd1, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8];
const JPEG_MARKERS_THAT_END_THE_HEADER: [u8; 2] = [0xd9, 0xda];
const JPEG_START_OF_FRAME_MARKERS: std::ops::RangeInclusive<u8> = 0xc0..=0xcf;
const JPEG_MARKERS_IN_THE_FRAME_RANGE_THAT_ARE_NOT_FRAMES: [u8; 3] = [0xc4, 0xc8, 0xcc];

pub struct ToolResultMeasure {
    pub text_bytes: usize,
    pub image_count: usize,
    pub image_tokens: Option<i64>,
}

impl ToolResultMeasure {
    pub const EMPTY: ToolResultMeasure = ToolResultMeasure {
        text_bytes: 0,
        image_count: 0,
        image_tokens: Some(0),
    };
}

#[derive(Deserialize)]
struct ResultPart<'part> {
    #[serde(rename = "type")]
    part_type: Option<Cow<'part, str>>,
    #[serde(borrow)]
    source: Option<ImageSource<'part>>,
}

#[derive(Deserialize)]
struct ImageSource<'part> {
    #[serde(borrow)]
    data: Option<Cow<'part, str>>,
}

pub fn measure_tool_result(result: &RawValue) -> ToolResultMeasure {
    let result_json = result.get();
    let mut measure = ToolResultMeasure {
        text_bytes: result_json.len(),
        image_count: 0,
        image_tokens: Some(0),
    };
    if !result_json.starts_with('[') {
        return measure;
    }
    let Ok(result_parts) = serde_json::from_str::<Vec<&RawValue>>(result_json) else {
        return measure;
    };
    let mut tokens_of_the_images_sized: Option<i64> = None;
    for result_part in result_parts {
        let Ok(part) = serde_json::from_str::<ResultPart>(result_part.get()) else {
            continue;
        };
        if part.part_type.as_deref() != Some(IMAGE_PART) {
            continue;
        }
        measure.image_count += 1;
        measure.text_bytes = measure.text_bytes.saturating_sub(result_part.get().len());
        if let Some(image_tokens) = part
            .source
            .and_then(|source| source.data)
            .and_then(|base64_data| bytes_from_base64(&base64_data))
            .and_then(|image| pixel_size(&image))
            .and_then(|(width, height)| billed_image_tokens(width, height))
        {
            tokens_of_the_images_sized =
                Some(tokens_of_the_images_sized.unwrap_or(0) + image_tokens);
        }
    }
    if measure.image_count > 0 {
        measure.image_tokens = tokens_of_the_images_sized;
    }
    measure
}

fn billed_image_tokens(width: u32, height: u32) -> Option<i64> {
    if width == 0 || height == 0 {
        return None;
    }
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = 1f64
        .min(LONGEST_EDGE_BEFORE_SCALING / width.max(height))
        .min((MOST_PIXELS_BEFORE_SCALING / (width * height)).sqrt());
    let scaled_width = (width * scale).floor().max(1.0);
    let scaled_height = (height * scale).floor().max(1.0);
    Some((scaled_width * scaled_height / PIXELS_PER_IMAGE_TOKEN).ceil() as i64)
}

fn bytes_from_base64(base64_text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(base64_text.len() / 4 * 3);
    let mut pending_bits: u32 = 0;
    let mut pending_bit_count = 0;
    for character in base64_text
        .bytes()
        .take_while(|character| *character != b'=')
    {
        let six_bits = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'\r' | b'\n' => continue,
            _ => return None,
        };
        pending_bits = (pending_bits << 6) | u32::from(six_bits);
        pending_bit_count += 6;
        if pending_bit_count >= 8 {
            pending_bit_count -= 8;
            bytes.push((pending_bits >> pending_bit_count) as u8);
            pending_bits &= (1 << pending_bit_count) - 1;
        }
    }
    Some(bytes)
}

fn pixel_size(image: &[u8]) -> Option<(u32, u32)> {
    png_pixel_size(image)
        .or_else(|| gif_pixel_size(image))
        .or_else(|| webp_pixel_size(image))
        .or_else(|| jpeg_pixel_size(image))
}

fn png_pixel_size(image: &[u8]) -> Option<(u32, u32)> {
    if !image.starts_with(PNG_SIGNATURE) || image.get(12..16)? != PNG_HEADER_CHUNK {
        return None;
    }
    Some((big_endian_u32(image, 16)?, big_endian_u32(image, 20)?))
}

fn gif_pixel_size(image: &[u8]) -> Option<(u32, u32)> {
    if !GIF_SIGNATURES
        .iter()
        .any(|signature| image.starts_with(signature))
    {
        return None;
    }
    Some((little_endian_u16(image, 6)?, little_endian_u16(image, 8)?))
}

fn webp_pixel_size(image: &[u8]) -> Option<(u32, u32)> {
    if !image.starts_with(RIFF_SIGNATURE) || image.get(8..12)? != WEBP_SIGNATURE {
        return None;
    }
    match image.get(12..16)? {
        chunk if chunk == WEBP_LOSSY_CHUNK => {
            if image.get(23..26)? != WEBP_LOSSY_FRAME_START {
                return None;
            }
            Some((
                little_endian_u16(image, 26)? & WEBP_FOURTEEN_BIT_EDGE,
                little_endian_u16(image, 28)? & WEBP_FOURTEEN_BIT_EDGE,
            ))
        }
        chunk if chunk == WEBP_LOSSLESS_CHUNK => {
            if *image.get(20)? != WEBP_LOSSLESS_SIGNATURE {
                return None;
            }
            let edges = u32::from_le_bytes(image.get(21..25)?.try_into().ok()?);
            Some((
                (edges & WEBP_FOURTEEN_BIT_EDGE) + 1,
                ((edges >> 14) & WEBP_FOURTEEN_BIT_EDGE) + 1,
            ))
        }
        chunk if chunk == WEBP_EXTENDED_CHUNK => Some((
            little_endian_u24(image, 24)? + 1,
            little_endian_u24(image, 27)? + 1,
        )),
        _ => None,
    }
}

fn jpeg_pixel_size(image: &[u8]) -> Option<(u32, u32)> {
    if !image.starts_with(JPEG_START_OF_IMAGE) {
        return None;
    }
    let mut position = JPEG_START_OF_IMAGE.len();
    loop {
        if *image.get(position)? != JPEG_MARKER_START {
            return None;
        }
        while *image.get(position)? == JPEG_MARKER_START {
            position += 1;
        }
        let marker = *image.get(position)?;
        position += 1;
        if JPEG_MARKERS_WITHOUT_A_LENGTH.contains(&marker) {
            continue;
        }
        if JPEG_MARKERS_THAT_END_THE_HEADER.contains(&marker) {
            return None;
        }
        if JPEG_START_OF_FRAME_MARKERS.contains(&marker)
            && !JPEG_MARKERS_IN_THE_FRAME_RANGE_THAT_ARE_NOT_FRAMES.contains(&marker)
        {
            let height = big_endian_u16(image, position + 3)?;
            let width = big_endian_u16(image, position + 5)?;
            return Some((width, height));
        }
        position += usize::try_from(big_endian_u16(image, position)?).ok()?;
    }
}

fn big_endian_u32(image: &[u8], position: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        image.get(position..position + 4)?.try_into().ok()?,
    ))
}

fn big_endian_u16(image: &[u8], position: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(
        image.get(position..position + 2)?.try_into().ok()?,
    )))
}

fn little_endian_u16(image: &[u8], position: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(
        image.get(position..position + 2)?.try_into().ok()?,
    )))
}

fn little_endian_u24(image: &[u8], position: usize) -> Option<u32> {
    let edge = image.get(position..position + 3)?;
    Some(u32::from(edge[0]) | (u32::from(edge[1]) << 8) | (u32::from(edge[2]) << 16))
}
