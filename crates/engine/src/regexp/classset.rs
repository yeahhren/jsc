use super::charset::CharSet;

#[derive(Clone, Default, Debug)]
pub struct ClassSet {
    pub chars: CharSet,
    pub strings: Vec<Vec<u32>>,
}

impl ClassSet {
    pub fn from_chars(chars: CharSet) -> ClassSet {
        ClassSet { chars, strings: Vec::new() }
    }

    pub fn from_strings(strings: Vec<Vec<u32>>) -> ClassSet {
        let mut set = ClassSet::default();
        for s in strings {
            set.add_string(s);
        }
        set
    }

    pub fn add_string(&mut self, s: Vec<u32>) {
        if s.len() == 1 {
            self.chars.add(s[0], s[0]);
        } else if !self.strings.contains(&s) {
            self.strings.push(s);
        }
    }

    pub fn union(&self, other: &ClassSet) -> ClassSet {
        let mut out = ClassSet { chars: self.chars.union(&other.chars), strings: self.strings.clone() };
        for s in &other.strings {
            if !out.strings.contains(s) {
                out.strings.push(s.clone());
            }
        }
        out
    }

    pub fn intersect(&self, other: &ClassSet) -> ClassSet {
        ClassSet {
            chars: self.chars.intersect(&other.chars),
            strings: self.strings.iter().filter(|s| other.strings.contains(s)).cloned().collect(),
        }
    }

    pub fn subtract(&self, other: &ClassSet) -> ClassSet {
        ClassSet {
            chars: self.chars.subtract(&other.chars),
            strings: self.strings.iter().filter(|s| !other.strings.contains(s)).cloned().collect(),
        }
    }

    pub fn negate(&self) -> ClassSet {
        ClassSet::from_chars(self.chars.negate())
    }
}
