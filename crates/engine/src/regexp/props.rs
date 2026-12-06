use super::charset::CharSet;
use super::classset::ClassSet;
use icu_collections::codepointinvlist::CodePointInversionList;
use icu_properties::props::{BasicEmoji, GeneralCategory, GeneralCategoryGroup, Script};
use icu_properties::script::ScriptWithExtensions;
use icu_properties::{CodePointMapData, CodePointSetData, EmojiSetData, PropertyParser};

const MAX: u32 = 0x10FFFF;

fn from_list(list: &CodePointInversionList<'_>) -> CharSet {
    let ranges: Vec<(u32, u32)> = list.iter_ranges().map(|r| (*r.start(), *r.end())).collect();
    CharSet::from_ranges(&ranges)
}

fn general_category(value: &str) -> Option<CharSet> {
    let group = PropertyParser::<GeneralCategoryGroup>::new().get_strict(value)?;
    let set = CodePointMapData::<GeneralCategory>::new().get_set_for_value_group(group);
    let ranges: Vec<(u32, u32)> = set.as_borrowed().iter_ranges().map(|r| (*r.start(), *r.end())).collect();
    Some(CharSet::from_ranges(&ranges))
}

fn script(value: &str) -> Option<Script> {
    PropertyParser::<Script>::new().get_strict(value)
}

fn script_set(value: &str) -> Option<CharSet> {
    let script = script(value)?;
    let set = CodePointMapData::<Script>::new().get_set_for_value(script);
    let ranges: Vec<(u32, u32)> = set.as_borrowed().iter_ranges().map(|r| (*r.start(), *r.end())).collect();
    Some(CharSet::from_ranges(&ranges))
}

fn script_extensions_set(value: &str) -> Option<CharSet> {
    let script = script(value)?;
    let list = ScriptWithExtensions::new().get_script_extensions_set(script);
    Some(from_list(&list))
}

fn binary(name: &str) -> Option<CharSet> {
    let name = if name == "space" { "White_Space" } else { name };
    let data = CodePointSetData::new_for_ecma262(name.as_bytes())?;
    let ranges: Vec<(u32, u32)> = data.iter_ranges().map(|r| (*r.start(), *r.end())).collect();
    Some(CharSet::from_ranges(&ranges))
}

fn basic_emoji() -> Option<ClassSet> {
    let data = EmojiSetData::try_new_unstable::<BasicEmoji>(&icu_properties::provider::Baked).ok()?;
    let list = data.to_code_point_inversion_list_string_list();
    let mut set = ClassSet::from_chars(from_list(list.code_points()));
    for s in list.strings().iter() {
        set.add_string(s.chars().map(|c| c as u32).collect());
    }
    Some(set)
}

fn keycap_sequences() -> ClassSet {
    let keys = "0123456789#*";
    ClassSet::from_strings(keys.chars().map(|c| vec![c as u32, 0xFE0F, 0x20E3]).collect())
}

fn strings_property(name: &str) -> Option<ClassSet> {
    match name {
        "Basic_Emoji" => basic_emoji(),
        "Emoji_Keycap_Sequence" => Some(keycap_sequences()),
        _ => None,
    }
}

pub fn property(name: &str, value: Option<&str>, sets_mode: bool) -> Result<ClassSet, String> {
    let invalid = || match value {
        Some(v) => format!("Invalid property name: \\p{{{name}={v}}}"),
        None => format!("Invalid property name: \\p{{{name}}}"),
    };
    let found = match value {
        Some(v) => match name {
            "General_Category" | "gc" => general_category(v),
            "Script" | "sc" => script_set(v),
            "Script_Extensions" | "scx" => script_extensions_set(v),
            _ => None,
        },
        None => match name {
            "Any" => Some(CharSet::from_ranges(&[(0, MAX)])),
            "ASCII" => Some(CharSet::from_ranges(&[(0, 0x7F)])),
            "Assigned" => general_category("Cn").map(|s| s.negate()),
            _ => general_category(name).or_else(|| binary(name)),
        },
    };
    if let Some(chars) = found {
        return Ok(ClassSet::from_chars(chars));
    }
    if value.is_none() && sets_mode {
        if let Some(set) = strings_property(name) {
            return Ok(set);
        }
    }
    Err(invalid())
}
