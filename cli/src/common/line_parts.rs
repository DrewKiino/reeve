const SHORTEST_STRING_KEPT_APART: usize = 200;
const WHOLE_LINE: u8 = b'w';
const LINE_WITH_PARTS_TAKEN_OUT: u8 = b'p';
const PART_MARK: u8 = 1;
const STRING_QUOTE: u8 = b'"';
const ESCAPE: u8 = b'\\';

pub fn take_long_strings_out(
    line: &[u8],
    mut keep_part: impl FnMut(&[u8]) -> Result<i64, String>,
) -> Result<Vec<u8>, String> {
    let mut skeleton = Vec::with_capacity(line.len().min(4096));
    if line.contains(&PART_MARK) {
        skeleton.push(WHOLE_LINE);
        skeleton.extend_from_slice(line);
        return Ok(skeleton);
    }
    skeleton.push(LINE_WITH_PARTS_TAKEN_OUT);
    let mut copied_to = 0;
    let mut position = 0;
    while position < line.len() {
        if line[position] != STRING_QUOTE {
            position += 1;
            continue;
        }
        let string_start = position + 1;
        let Some(string_end) = end_of_the_string(line, string_start) else {
            break;
        };
        if string_end - string_start >= SHORTEST_STRING_KEPT_APART {
            let part_id = keep_part(&line[string_start..string_end])?;
            skeleton.extend_from_slice(&line[copied_to..string_start]);
            skeleton.push(PART_MARK);
            skeleton.extend_from_slice(part_id.to_string().as_bytes());
            copied_to = string_end;
        }
        position = string_end + 1;
    }
    skeleton.extend_from_slice(&line[copied_to..]);
    Ok(skeleton)
}

pub fn put_long_strings_back(
    skeleton: &[u8],
    mut part: impl FnMut(i64) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let Some((form, rest)) = skeleton.split_first() else {
        return Err("a kept line is empty where its form should be".to_owned());
    };
    if *form == WHOLE_LINE {
        return Ok(rest.to_vec());
    }
    let mut line = Vec::with_capacity(rest.len());
    let mut remaining = rest;
    while let Some(mark) = remaining.iter().position(|byte| *byte == PART_MARK) {
        line.extend_from_slice(&remaining[..mark]);
        let after_the_mark = &remaining[mark + 1..];
        let digits = after_the_mark
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let part_id = std::str::from_utf8(&after_the_mark[..digits])
            .ok()
            .and_then(|digits| digits.parse().ok())
            .ok_or("a kept line names no part after its mark")?;
        line.extend_from_slice(&part(part_id)?);
        remaining = &after_the_mark[digits..];
    }
    line.extend_from_slice(remaining);
    Ok(line)
}

fn end_of_the_string(line: &[u8], string_start: usize) -> Option<usize> {
    let mut position = string_start;
    while position < line.len() {
        match line[position] {
            STRING_QUOTE => return Some(position),
            ESCAPE => position += 2,
            _ => position += 1,
        }
    }
    None
}
