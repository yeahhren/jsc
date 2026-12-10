use crate::value::JsResult;

const MIN_GALLOP: usize = 7;

fn min_run(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

fn gallop_left<T: Copy, F: FnMut(T, T) -> JsResult<bool>>(lt: &mut F, key: T, s: &[T], hint: usize) -> JsResult<usize> {
    let len = s.len() as isize;
    let hint = hint as isize;
    let (mut last, mut ofs): (isize, isize) = (0, 1);
    if lt(s[hint as usize], key)? {
        let max = len - hint;
        while ofs < max {
            if lt(s[(hint + ofs) as usize], key)? {
                last = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        if ofs > max {
            ofs = max;
        }
        last += hint;
        ofs += hint;
    } else {
        let max = hint + 1;
        while ofs < max {
            if lt(s[(hint - ofs) as usize], key)? {
                break;
            }
            last = ofs;
            ofs = (ofs << 1) + 1;
        }
        if ofs > max {
            ofs = max;
        }
        let t = last;
        last = hint - ofs;
        ofs = hint - t;
    }
    last += 1;
    while last < ofs {
        let m = last + ((ofs - last) >> 1);
        if lt(s[m as usize], key)? {
            last = m + 1;
        } else {
            ofs = m;
        }
    }
    Ok(ofs as usize)
}

fn gallop_right<T: Copy, F: FnMut(T, T) -> JsResult<bool>>(lt: &mut F, key: T, s: &[T], hint: usize) -> JsResult<usize> {
    let len = s.len() as isize;
    let hint = hint as isize;
    let (mut last, mut ofs): (isize, isize) = (0, 1);
    if lt(key, s[hint as usize])? {
        let max = hint + 1;
        while ofs < max {
            if lt(key, s[(hint - ofs) as usize])? {
                last = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        if ofs > max {
            ofs = max;
        }
        let t = last;
        last = hint - ofs;
        ofs = hint - t;
    } else {
        let max = len - hint;
        while ofs < max {
            if lt(key, s[(hint + ofs) as usize])? {
                break;
            }
            last = ofs;
            ofs = (ofs << 1) + 1;
        }
        if ofs > max {
            ofs = max;
        }
        last += hint;
        ofs += hint;
    }
    last += 1;
    while last < ofs {
        let m = last + ((ofs - last) >> 1);
        if lt(key, s[m as usize])? {
            ofs = m;
        } else {
            last = m + 1;
        }
    }
    Ok(ofs as usize)
}

struct Sorter<'a, T: Copy, F> {
    a: &'a mut [T],
    tmp: Vec<T>,
    runs: Vec<(usize, usize)>,
    min_gallop: usize,
    lt: F,
}

impl<T: Copy, F: FnMut(T, T) -> JsResult<bool>> Sorter<'_, T, F> {
    fn count_run(&mut self, lo: usize, hi: usize) -> JsResult<usize> {
        if lo + 1 == hi {
            return Ok(1);
        }
        let a = &mut *self.a;
        let lt = &mut self.lt;
        let mut i = lo + 2;
        let desc = lt(a[lo + 1], a[lo])?;
        if desc {
            while i < hi && lt(a[i], a[i - 1])? {
                i += 1;
            }
            a[lo..i].reverse();
        } else {
            while i < hi && !lt(a[i], a[i - 1])? {
                i += 1;
            }
        }
        Ok(i - lo)
    }

    fn insertion(&mut self, lo: usize, hi: usize, mut start: usize) -> JsResult<()> {
        let a = &mut *self.a;
        let lt = &mut self.lt;
        while start < hi {
            let p = a[start];
            let (mut l, mut r) = (lo, start);
            while l < r {
                let m = l + ((r - l) >> 1);
                if lt(p, a[m])? {
                    r = m;
                } else {
                    l = m + 1;
                }
            }
            a.copy_within(l..start, l + 1);
            a[l] = p;
            start += 1;
        }
        Ok(())
    }

    fn merge_at(&mut self, i: usize) -> JsResult<()> {
        let (mut base_a, mut len_a) = self.runs[i];
        let (base_b, mut len_b) = self.runs[i + 1];
        self.runs[i].1 = len_a + len_b;
        self.runs.remove(i + 1);
        let k = gallop_right(&mut self.lt, self.a[base_b], &self.a[base_a..base_a + len_a], 0)?;
        base_a += k;
        len_a -= k;
        if len_a == 0 {
            return Ok(());
        }
        len_b = gallop_left(&mut self.lt, self.a[base_a + len_a - 1], &self.a[base_b..base_b + len_b], len_b - 1)?;
        if len_b == 0 {
            return Ok(());
        }
        if len_a <= len_b {
            self.merge_lo(base_a, len_a, base_b, len_b)
        } else {
            self.merge_hi(base_a, len_a, base_b, len_b)
        }
    }

    fn merge_lo(&mut self, base_a: usize, mut len_a: usize, base_b: usize, mut len_b: usize) -> JsResult<()> {
        self.tmp.clear();
        self.tmp.extend_from_slice(&self.a[base_a..base_a + len_a]);
        let Sorter { a, tmp, lt, min_gallop, .. } = self;
        let (mut dest, mut ca, mut cb) = (base_a, 0usize, base_b);
        a[dest] = a[cb];
        dest += 1;
        cb += 1;
        len_b -= 1;
        if len_b == 0 {
            a[dest..dest + len_a].copy_from_slice(&tmp[ca..ca + len_a]);
            return Ok(());
        }
        if len_a == 1 {
            a.copy_within(cb..cb + len_b, dest);
            a[dest + len_b] = tmp[ca];
            return Ok(());
        }
        let mut mg = *min_gallop;
        let copy_b = 'outer: loop {
            let (mut ac, mut bc) = (0usize, 0usize);
            loop {
                if lt(a[cb], tmp[ca])? {
                    a[dest] = a[cb];
                    dest += 1;
                    cb += 1;
                    bc += 1;
                    ac = 0;
                    len_b -= 1;
                    if len_b == 0 {
                        break 'outer false;
                    }
                    if bc >= mg {
                        break;
                    }
                } else {
                    a[dest] = tmp[ca];
                    dest += 1;
                    ca += 1;
                    ac += 1;
                    bc = 0;
                    len_a -= 1;
                    if len_a == 1 {
                        break 'outer true;
                    }
                    if ac >= mg {
                        break;
                    }
                }
            }
            mg += 1;
            loop {
                if mg > 1 {
                    mg -= 1;
                }
                *min_gallop = mg;
                let k = gallop_right(lt, a[cb], &tmp[ca..ca + len_a], 0)?;
                ac = k;
                if k != 0 {
                    a[dest..dest + k].copy_from_slice(&tmp[ca..ca + k]);
                    dest += k;
                    ca += k;
                    len_a -= k;
                    if len_a == 1 {
                        break 'outer true;
                    }
                    if len_a == 0 {
                        break 'outer false;
                    }
                }
                a[dest] = a[cb];
                dest += 1;
                cb += 1;
                len_b -= 1;
                if len_b == 0 {
                    break 'outer false;
                }
                let k = gallop_left(lt, tmp[ca], &a[cb..cb + len_b], 0)?;
                bc = k;
                if k != 0 {
                    a.copy_within(cb..cb + k, dest);
                    dest += k;
                    cb += k;
                    len_b -= k;
                    if len_b == 0 {
                        break 'outer false;
                    }
                }
                a[dest] = tmp[ca];
                dest += 1;
                ca += 1;
                len_a -= 1;
                if len_a == 1 {
                    break 'outer true;
                }
                if ac < MIN_GALLOP && bc < MIN_GALLOP {
                    break;
                }
            }
            mg += 1;
            *min_gallop = mg;
        };
        *min_gallop = mg;
        if copy_b {
            a.copy_within(cb..cb + len_b, dest);
            a[dest + len_b] = tmp[ca];
        } else if len_a != 0 {
            a[dest..dest + len_a].copy_from_slice(&tmp[ca..ca + len_a]);
        }
        Ok(())
    }

    fn merge_hi(&mut self, base_a: usize, mut len_a: usize, base_b: usize, mut len_b: usize) -> JsResult<()> {
        self.tmp.clear();
        self.tmp.extend_from_slice(&self.a[base_b..base_b + len_b]);
        let Sorter { a, tmp, lt, min_gallop, .. } = self;
        let mut dest = (base_b + len_b - 1) as isize;
        let mut cb = len_b as isize - 1;
        let mut ca = (base_a + len_a) as isize - 1;
        a[dest as usize] = a[ca as usize];
        dest -= 1;
        ca -= 1;
        len_a -= 1;
        if len_a == 0 {
            let d = (dest + 1) as usize - len_b;
            a[d..d + len_b].copy_from_slice(&tmp[..len_b]);
            return Ok(());
        }
        if len_b == 1 {
            dest -= len_a as isize;
            ca -= len_a as isize;
            a.copy_within((ca + 1) as usize..(ca + 1) as usize + len_a, (dest + 1) as usize);
            a[dest as usize] = tmp[cb as usize];
            return Ok(());
        }
        let mut mg = *min_gallop;
        let copy_a = 'outer: loop {
            let (mut ac, mut bc) = (0usize, 0usize);
            loop {
                if lt(tmp[cb as usize], a[ca as usize])? {
                    a[dest as usize] = a[ca as usize];
                    dest -= 1;
                    ca -= 1;
                    ac += 1;
                    bc = 0;
                    len_a -= 1;
                    if len_a == 0 {
                        break 'outer false;
                    }
                    if ac >= mg {
                        break;
                    }
                } else {
                    a[dest as usize] = tmp[cb as usize];
                    dest -= 1;
                    cb -= 1;
                    bc += 1;
                    ac = 0;
                    len_b -= 1;
                    if len_b == 1 {
                        break 'outer true;
                    }
                    if bc >= mg {
                        break;
                    }
                }
            }
            mg += 1;
            loop {
                if mg > 1 {
                    mg -= 1;
                }
                *min_gallop = mg;
                let k = len_a - gallop_right(lt, tmp[cb as usize], &a[base_a..base_a + len_a], len_a - 1)?;
                ac = k;
                if k != 0 {
                    dest -= k as isize;
                    ca -= k as isize;
                    a.copy_within((ca + 1) as usize..(ca + 1) as usize + k, (dest + 1) as usize);
                    len_a -= k;
                    if len_a == 0 {
                        break 'outer false;
                    }
                }
                a[dest as usize] = tmp[cb as usize];
                dest -= 1;
                cb -= 1;
                len_b -= 1;
                if len_b == 1 {
                    break 'outer true;
                }
                let k = len_b - gallop_left(lt, a[ca as usize], &tmp[..len_b], len_b - 1)?;
                bc = k;
                if k != 0 {
                    dest -= k as isize;
                    cb -= k as isize;
                    let (d, s) = ((dest + 1) as usize, (cb + 1) as usize);
                    a[d..d + k].copy_from_slice(&tmp[s..s + k]);
                    len_b -= k;
                    if len_b == 1 {
                        break 'outer true;
                    }
                    if len_b == 0 {
                        break 'outer false;
                    }
                }
                a[dest as usize] = a[ca as usize];
                dest -= 1;
                ca -= 1;
                len_a -= 1;
                if len_a == 0 {
                    break 'outer false;
                }
                if ac < MIN_GALLOP && bc < MIN_GALLOP {
                    break;
                }
            }
            mg += 1;
            *min_gallop = mg;
        };
        *min_gallop = mg;
        if copy_a {
            dest -= len_a as isize;
            ca -= len_a as isize;
            a.copy_within((ca + 1) as usize..(ca + 1) as usize + len_a, (dest + 1) as usize);
            a[dest as usize] = tmp[cb as usize];
        } else if len_b != 0 {
            let d = (dest + 1) as usize - len_b;
            a[d..d + len_b].copy_from_slice(&tmp[..len_b]);
        }
        Ok(())
    }

    fn collapse(&mut self) -> JsResult<()> {
        while self.runs.len() > 1 {
            let r = &self.runs;
            let mut k = r.len() - 2;
            if (k > 0 && r[k - 1].1 <= r[k].1 + r[k + 1].1) || (k > 1 && r[k - 2].1 <= r[k - 1].1 + r[k].1) {
                if r[k - 1].1 < r[k + 1].1 {
                    k -= 1;
                }
                self.merge_at(k)?;
            } else if r[k].1 <= r[k + 1].1 {
                self.merge_at(k)?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn force_collapse(&mut self) -> JsResult<()> {
        while self.runs.len() > 1 {
            let r = &self.runs;
            let mut k = r.len() - 2;
            if k > 0 && r[k - 1].1 < r[k + 1].1 {
                k -= 1;
            }
            self.merge_at(k)?;
        }
        Ok(())
    }
}

pub fn sort_by<T: Copy, F: FnMut(T, T) -> JsResult<bool>>(a: &mut [T], lt: F) -> JsResult<()> {
    let n = a.len();
    if n < 2 {
        return Ok(());
    }
    let mut s = Sorter { a, tmp: Vec::new(), runs: Vec::new(), min_gallop: MIN_GALLOP, lt };
    let mr = min_run(n);
    let (mut lo, mut rem) = (0usize, n);
    while rem != 0 {
        let mut rl = s.count_run(lo, lo + rem)?;
        if rl < mr {
            let f = mr.min(rem);
            s.insertion(lo, lo + f, lo + rl)?;
            rl = f;
        }
        s.runs.push((lo, rl));
        s.collapse()?;
        lo += rl;
        rem -= rl;
    }
    s.force_collapse()
}
