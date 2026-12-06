use super::components::Components;
use super::render::Piece;
use crate::builtins::intl::data::digits_of;

fn wanted(c: &Components, kind: &str) -> bool {
    match kind {
        "era" => c.era.is_some() || c.year.is_some(),
        "year" | "relatedYear" | "yearName" => c.year.is_some() || c.era.is_some(),
        "month" => c.month.is_some(),
        "day" => c.day.is_some(),
        "weekday" => c.weekday.is_some(),
        "dayPeriod" => c.day_period.is_some() || c.hour.is_some(),
        "hour" => c.hour.is_some(),
        "minute" => c.minute.is_some(),
        "second" => c.second.is_some(),
        "fractionalSecond" => c.fractional.is_some(),
        "timeZoneName" => c.zone_name.is_some(),
        _ => true,
    }
}

pub fn filter(pieces: Vec<Piece>, c: &Components) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut removed = false;
    for piece in pieces {
        if piece.kind == "literal" {
            match out.last_mut() {
                Some(last) if last.kind == "literal" && removed => {}
                Some(last) if last.kind == "literal" => last.text.push_str(&piece.text),
                _ => out.push(piece),
            }
            removed = false;
            continue;
        }
        if wanted(c, piece.kind) {
            removed = false;
            out.push(piece);
        } else {
            removed = true;
        }
    }
    while out.first().is_some_and(|p| p.kind == "literal") {
        out.remove(0);
    }
    while out.last().is_some_and(|p| p.kind == "literal") {
        out.pop();
    }
    out
}

fn zero(numbering: &str) -> char {
    digits_of(numbering).and_then(|d| d.chars().next()).unwrap_or('0')
}

fn pad(text: &str, zero: char) -> String {
    if text.chars().count() >= 2 {
        text.to_string()
    } else {
        format!("{zero}{text}")
    }
}

fn two_digit_year(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > 2 {
        chars[chars.len() - 2..].iter().collect()
    } else {
        text.to_string()
    }
}

fn is_numeric_text(text: &str, numbering: &str) -> bool {
    let table = digits_of(numbering).unwrap_or("");
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || table.contains(c))
}

pub fn fixups(pieces: &mut [Piece], c: &Components, numbering: &str, h24: bool, short_year: bool) {
    let z = zero(numbering);
    for piece in pieces.iter_mut() {
        if !is_numeric_text(&piece.text, numbering) {
            continue;
        }
        let two = |v: Option<&str>| v == Some("2-digit");
        if short_year && piece.kind == "year" {
            piece.text = two_digit_year(&piece.text);
        }
        match piece.kind {
            "year" if two(c.year) => piece.text = two_digit_year(&piece.text),
            "month" if two(c.month) => piece.text = pad(&piece.text, z),
            "day" if two(c.day) => piece.text = pad(&piece.text, z),
            "hour" if two(c.hour) => piece.text = pad(&piece.text, z),
            "minute" if two(c.minute) => piece.text = pad(&piece.text, z),
            "second" if two(c.second) => piece.text = pad(&piece.text, z),
            _ => {}
        }
        if piece.kind == "hour" && h24 && piece.text.chars().all(|ch| ch == z) {
            let digits = digits_of(numbering).unwrap_or("0123456789");
            let d: Vec<char> = digits.chars().collect();
            piece.text = format!("{}{}", d.get(2).copied().unwrap_or('2'), d.get(4).copied().unwrap_or('4'));
        }
    }
}
