use icu_locale::{Locale, LocaleExpander};

const RIGHT_TO_LEFT: &[&str] = &[
    "Adlm", "Arab", "Aran", "Armi", "Avst", "Chrs", "Cprt", "Elym", "Hatr", "Hebr", "Hung", "Khar", "Lydi", "Mand",
    "Mani", "Mend", "Merc", "Mero", "Narb", "Nbat", "Nkoo", "Orkh", "Ougr", "Palm", "Phli", "Phlp", "Phlv", "Phnx",
    "Prti", "Rohg", "Samr", "Sarb", "Sogd", "Sogo", "Syrc", "Syre", "Syrj", "Syrn", "Thaa", "Wara", "Yezi",
];

const LEFT_TO_RIGHT: &[&str] = &[
    "Afak", "Aghb", "Ahom", "Armn", "Bali", "Bamu", "Bass", "Batk", "Beng", "Bhks", "Bopo", "Brah", "Bugi", "Buhd",
    "Cakm", "Cans", "Cari", "Cham", "Cher", "Copt", "Cyrl", "Cyrs", "Deva", "Dogr", "Dsrt", "Dupl", "Egyp", "Ethi",
    "Geor", "Glag", "Gong", "Gonm", "Goth", "Gran", "Grek", "Gujr", "Guru", "Hanb", "Hang", "Hani", "Hano", "Hans",
    "Hant", "Hira", "Hluw", "Hmng", "Hmnp", "Ital", "Jamo", "Java", "Jpan", "Kali", "Kana", "Kawi", "Khmr", "Khoj",
    "Kits", "Knda", "Kore", "Kthi", "Lana", "Laoo", "Latf", "Latg", "Latn", "Lepc", "Limb", "Lina", "Linb", "Lisu",
    "Lyci", "Mahj", "Maka", "Mlym", "Marc", "Medf", "Mong", "Modi", "Mroo", "Mtei", "Mult", "Mymr", "Nagm", "Nand",
    "Newa", "Nshu", "Ogam", "Olck", "Orya", "Osge", "Osma", "Pauc", "Perm", "Phag", "Plrd", "Rjng", "Runr", "Sund",
    "Saur", "Shaw", "Shrd", "Sidd", "Sind", "Sinh", "Sora", "Soyo", "Sylo", "Tagb", "Takr", "Tale", "Talu", "Taml",
    "Tang", "Tavt", "Telu", "Tfng", "Tglg", "Thai", "Tibt", "Tirh", "Toto", "Ugar", "Vaii", "Vith", "Xpeo", "Xsux",
    "Yiii", "Zanb",
];

fn script_of(locale: &Locale) -> Option<String> {
    if let Some(script) = locale.id.script {
        return Some(script.to_string());
    }
    let mut id = locale.id.clone();
    LocaleExpander::new_extended().maximize(&mut id);
    if id.language.is_unknown() && id.script.is_none() {
        return Some("Latn".to_string());
    }
    id.script.map(|s| s.to_string())
}

pub fn direction(locale: &Locale) -> Option<&'static str> {
    let script = script_of(locale)?;
    if RIGHT_TO_LEFT.contains(&script.as_str()) {
        Some("rtl")
    } else if LEFT_TO_RIGHT.contains(&script.as_str()) {
        Some("ltr")
    } else {
        None
    }
}
