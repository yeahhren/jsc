const BUCKETS: usize = 1_000_000;

pub struct Stats {
    hist: Vec<u32>,
    pub total: u64,
    pub errors: u64,
    pub non2xx: u64,
    pub max_us: u64,
}

impl Stats {
    pub fn new() -> Stats {
        Stats { hist: vec![0; BUCKETS], total: 0, errors: 0, non2xx: 0, max_us: 0 }
    }

    pub fn record(&mut self, us: u64, status: u16) {
        self.total += 1;
        if !(200..300).contains(&status) {
            self.non2xx += 1;
        }
        self.hist[(us as usize).min(BUCKETS - 1)] += 1;
        if us > self.max_us {
            self.max_us = us;
        }
    }

    pub fn merge(&mut self, other: &Stats) {
        for (a, b) in self.hist.iter_mut().zip(other.hist.iter()) {
            *a += *b;
        }
        self.total += other.total;
        self.errors += other.errors;
        self.non2xx += other.non2xx;
        self.max_us = self.max_us.max(other.max_us);
    }

    pub fn percentile_us(&self, q: f64) -> u64 {
        if self.total == 0 {
            return 0;
        }
        let rank = ((self.total as f64) * q).ceil().max(1.0) as u64;
        let mut seen = 0u64;
        for (i, c) in self.hist.iter().enumerate() {
            seen += *c as u64;
            if seen >= rank {
                return if i == BUCKETS - 1 { self.max_us } else { i as u64 };
            }
        }
        self.max_us
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let mut s = Stats::new();
        for i in 1..=100 {
            s.record(i, if i == 100 { 500 } else { 200 });
        }
        assert_eq!(s.percentile_us(0.5), 50);
        assert_eq!(s.percentile_us(0.9), 90);
        assert_eq!(s.percentile_us(0.99), 99);
        assert_eq!(s.max_us, 100);
        assert_eq!(s.non2xx, 1);
    }
}
