pub struct LineMap {
    starts: Vec<u32>,
    ascii: bool,
}

impl LineMap {
    pub fn new(src: &str) -> LineMap {
        let bytes = src.as_bytes();
        let mut starts = vec![0u32];
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => starts.push(i as u32 + 1),
                b'\r' => {
                    if bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                    starts.push(i as u32 + 1);
                }
                0xE2 if bytes.get(i + 1) == Some(&0x80) && matches!(bytes.get(i + 2), Some(0xA8 | 0xA9)) => {
                    starts.push(i as u32 + 3);
                    i += 2;
                }
                _ => {}
            }
            i += 1;
        }
        LineMap { starts, ascii: src.is_ascii() }
    }

    pub fn locate(&self, src: &str, offset: u32) -> (u32, u32) {
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.starts[line];
        let col = if self.ascii {
            offset - start
        } else {
            src.get(start as usize..offset as usize).map_or(offset - start, |s| s.encode_utf16().count() as u32)
        };
        (line as u32 + 1, col + 1)
    }
}
