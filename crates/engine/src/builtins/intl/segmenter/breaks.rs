use icu_segmenter::options::{SentenceBreakInvariantOptions, WordBreakInvariantOptions};
use icu_segmenter::{GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter};

pub struct Breaks {
    pub bounds: Vec<usize>,
    pub word_like: Vec<bool>,
}

fn normalized(mut bounds: Vec<usize>, len: usize) -> Vec<usize> {
    if bounds.first() != Some(&0) {
        bounds.insert(0, 0);
    }
    if bounds.last() != Some(&len) {
        bounds.push(len);
    }
    bounds.dedup();
    bounds
}

pub fn compute(granularity: &str, units: &[u16]) -> Breaks {
    match granularity {
        "word" => {
            let segmenter = WordSegmenter::new_auto(WordBreakInvariantOptions::default());
            let mut bounds = vec![0];
            let mut flags = Vec::new();
            for (at, kind) in segmenter.segment_utf16(units).iter_with_word_type() {
                if at == 0 {
                    continue;
                }
                bounds.push(at);
                flags.push(kind.is_word_like());
            }
            if units.is_empty() {
                return Breaks { bounds: vec![0], word_like: Vec::new() };
            }
            Breaks { bounds, word_like: flags }
        }
        "sentence" => {
            let segmenter = SentenceSegmenter::new(SentenceBreakInvariantOptions::default());
            let bounds = normalized(segmenter.segment_utf16(units).collect(), units.len());
            Breaks { bounds, word_like: Vec::new() }
        }
        _ => {
            let segmenter = GraphemeClusterSegmenter::new();
            let bounds = normalized(segmenter.segment_utf16(units).collect(), units.len());
            Breaks { bounds, word_like: Vec::new() }
        }
    }
}
