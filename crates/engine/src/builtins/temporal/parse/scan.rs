#[derive(Clone)]
pub struct Cur {
    chars: Vec<char>,
    pub pos: usize,
}

impl Cur {
    pub fn new(s: &str) -> Cur {
        Cur { chars: s.chars().collect(), pos: 0 }
    }

    pub fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    pub fn peek_at(&self, n: usize) -> Option<char> {
        self.chars.get(self.pos + n).copied()
    }

    pub fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    pub fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    pub fn eat_any(&mut self, set: &[char]) -> Option<char> {
        let c = self.peek()?;
        if set.contains(&c) {
            self.pos += 1;
            Some(c)
        } else {
            None
        }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.chars.len()
    }

    pub fn digits(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for k in 0..n {
            let d = self.peek_at(k)?.to_digit(10)?;
            if !self.chars[self.pos + k].is_ascii_digit() {
                return None;
            }
            v = v * 10 + d;
        }
        self.pos += n;
        Some(v)
    }

    pub fn next_is_digit(&self) -> bool {
        self.peek().is_some_and(|c| c.is_ascii_digit())
    }

    pub fn rest_from(&self, start: usize) -> String {
        self.chars[start..self.pos].iter().collect()
    }
}
