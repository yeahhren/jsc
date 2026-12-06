#[derive(Default, Debug)]
pub struct Meta {
    pub includes: Vec<String>,
    pub flags: Vec<String>,
    pub features: Vec<String>,
    pub negative_phase: Option<String>,
    pub negative_type: Option<String>,
}

impl Meta {
    pub fn has_flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
}

fn inline_list(rest: &str) -> Option<Vec<String>> {
    let rest = rest.trim();
    let inner = rest.strip_prefix('[')?.strip_suffix(']')?;
    Some(inner.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

pub fn parse(source: &str) -> Meta {
    let mut meta = Meta::default();
    let Some(start) = source.find("/*---") else {
        return meta;
    };
    let Some(len) = source[start..].find("---*/") else {
        return meta;
    };
    let block = &source[start + 5..start + len];
    let normalized = block.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        let key = trimmed.split(':').next().unwrap_or("");
        let rest = trimmed.get(key.len() + 1..).unwrap_or("");
        let indent = line.len() - line.trim_start().len();
        let target = match key {
            "includes" => Some(&mut meta.includes),
            "flags" => Some(&mut meta.flags),
            "features" => Some(&mut meta.features),
            _ => None,
        };
        if let Some(list) = target {
            if let Some(items) = inline_list(rest) {
                list.extend(items);
            } else {
                while i + 1 < lines.len() {
                    let next = lines[i + 1];
                    let next_indent = next.len() - next.trim_start().len();
                    match next.trim().strip_prefix("- ") {
                        Some(item) if next_indent >= indent => {
                            list.push(item.trim().to_string());
                            i += 1;
                        }
                        _ => break,
                    }
                }
            }
        } else if key == "negative" {
            while i + 1 < lines.len() {
                let next = lines[i + 1];
                let next_indent = next.len() - next.trim_start().len();
                if next.trim().is_empty() || next_indent <= indent {
                    break;
                }
                if let Some(v) = next.trim().strip_prefix("phase:") {
                    meta.negative_phase = Some(v.trim().to_string());
                } else if let Some(v) = next.trim().strip_prefix("type:") {
                    meta.negative_type = Some(v.trim().to_string());
                }
                i += 1;
            }
        }
        i += 1;
    }
    meta
}
