const MILLISECONDS_PER_SECOND: i64 = 1_000;
const SECONDS_PER_DAY: i64 = 86_400;
const DAYS_PER_400_YEARS: i64 = 146_097;
const DAYS_FROM_YEAR_ZERO_MARCH_TO_1970: i64 = 719_468;

pub fn unix_milliseconds_from_iso_timestamp(iso_timestamp: &str) -> Option<i64> {
    let bytes = iso_timestamp.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = decimal_number(&bytes[0..4])?;
    let month = decimal_number(&bytes[5..7])?;
    let day = decimal_number(&bytes[8..10])?;
    let hour = decimal_number(&bytes[11..13])?;
    let minute = decimal_number(&bytes[14..16])?;
    let second = decimal_number(&bytes[17..19])?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let after_seconds = &bytes[19..];
    let (milliseconds, zone) = match after_seconds.first() {
        Some(b'.') => {
            let fraction_digits = &after_seconds[1..];
            let fraction_digit_count = fraction_digits
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if fraction_digit_count == 0 {
                return None;
            }
            let milliseconds = fraction_digits
                .iter()
                .take(fraction_digit_count)
                .map(|digit| i64::from(digit - b'0'))
                .chain(std::iter::repeat(0))
                .take(3)
                .fold(0, |milliseconds, digit| milliseconds * 10 + digit);
            (milliseconds, &fraction_digits[fraction_digit_count..])
        }
        _ => (0, after_seconds),
    };
    if zone != b"Z" {
        return None;
    }
    let seconds_into_day = hour * 3_600 + minute * 60 + second;
    let unix_seconds = days_since_1970(year, month, day) * SECONDS_PER_DAY + seconds_into_day;
    Some(unix_seconds * MILLISECONDS_PER_SECOND + milliseconds)
}

fn decimal_number(digits: &[u8]) -> Option<i64> {
    let mut number = 0;
    for digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        number = number * 10 + i64::from(digit - b'0');
    }
    Some(number)
}

fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year_starting_in_march = if month <= 2 { year - 1 } else { year };
    let month_counted_from_march = if month > 2 { month - 3 } else { month + 9 };
    let era = year_starting_in_march.div_euclid(400);
    let year_of_era = year_starting_in_march.rem_euclid(400);
    let day_of_year = (153 * month_counted_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * DAYS_PER_400_YEARS + day_of_era - DAYS_FROM_YEAR_ZERO_MARCH_TO_1970
}
