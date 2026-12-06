use super::render::Piece;
use crate::builtins::temporal::iso::IsoTime;

fn english(width: &str, time: &IsoTime) -> &'static str {
    let narrow = width == "narrow";
    match time.hour {
        12 if time.minute == 0 && time.second == 0 => {
            if narrow {
                "n"
            } else {
                "noon"
            }
        }
        6..=11 => "in the morning",
        12..=17 => "in the afternoon",
        18..=20 => "in the evening",
        _ => "at night",
    }
}

pub fn flexible_name(language: &str, width: &str, time: &IsoTime) -> Option<&'static str> {
    match language {
        "en" => Some(english(width, time)),
        _ => None,
    }
}

pub fn apply(pieces: &mut Vec<Piece>, name: &'static str) {
    if let Some(index) = pieces.iter().position(|p| p.kind == "dayPeriod") {
        pieces[index].text = name.to_string();
        if index > 0 && pieces[index - 1].kind == "literal" {
            pieces[index - 1].text = " ".to_string();
        }
        return;
    }
    if let Some(index) = pieces.iter().position(|p| p.kind == "hour") {
        let source = pieces[index].source;
        pieces.insert(index + 1, Piece { kind: "dayPeriod", text: name.to_string(), source });
        pieces.insert(index + 1, Piece { kind: "literal", text: " ".to_string(), source });
        return;
    }
    pieces.push(Piece { kind: "dayPeriod", text: name.to_string(), source: "shared" });
}

pub fn append_year_suffix(pieces: &mut Vec<Piece>, language: &str) {
    if language != "zh" {
        return;
    }
    let Some(index) = pieces.iter().position(|p| p.kind == "yearName") else {
        return;
    };
    let followed = pieces.get(index + 1).is_some_and(|p| p.kind == "literal" && p.text.starts_with('\u{5e74}'));
    if !followed {
        let source = pieces[index].source;
        pieces.insert(index + 1, Piece { kind: "literal", text: "\u{5e74}".to_string(), source });
    }
}
