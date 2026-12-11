use super::casefold;
use super::charset::{self, CharSet, ClassTable};
use super::classset::ClassSet;
use super::props;
use super::program::{Flags, Inst, Mode, Program};
use super::analyze;
use oxc_allocator::Allocator;
use oxc_regular_expression::ast::*;
use oxc_regular_expression::{LiteralParser, Options};

struct Compiler {
    sets_mode: bool,
    insts: Vec<Inst>,
    sets: Vec<CharSet>,
    mode: Mode,
    unicode: bool,
    next_group: usize,
    names: Vec<(String, usize)>,
    registers: usize,
}

const LONE_BASE: u32 = 0x10F000;

pub fn pattern_text(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| match r {
            Ok(c) => c,
            Err(e) => char::from_u32(LONE_BASE + (e.unpaired_surrogate() as u32 - 0xD800)).unwrap_or('\u{FFFD}'),
        })
        .collect()
}

fn real(v: u32) -> u32 {
    if (LONE_BASE..LONE_BASE + 0x800).contains(&v) {
        0xD800 + (v - LONE_BASE)
    } else {
        v
    }
}

pub fn compile(pattern: &str, flags: &Flags) -> Result<Program, String> {
    let allocator = Allocator::default();
    let flag_text = if flags.unicode_sets {
        "v"
    } else if flags.unicode {
        "u"
    } else {
        ""
    };
    let ast = LiteralParser::new(&allocator, pattern, Some(flag_text), Options::default())
        .parse()
        .map_err(|e| e.to_string())?;
    let mut c = Compiler {
        insts: Vec::new(),
        sets: Vec::new(),
        mode: Mode { ignore_case: flags.ignore_case, multiline: flags.multiline, dot_all: flags.dot_all },
        unicode: flags.is_unicode(),
        sets_mode: flags.unicode_sets,
        next_group: 1,
        names: Vec::new(),
        registers: 0,
    };
    collect_names(&ast.body, &mut c.names, &mut 1);
    c.emit(Inst::Save(0));
    c.disjunction(&ast.body, false)?;
    c.emit(Inst::Save(1));
    c.emit(Inst::Match);
    let unicode = flags.is_unicode();
    let mut insts = c.insts;
    let info = analyze::run(&mut insts, &c.sets, unicode);
    let finder = |units: &[u16]| {
        (units.len() >= 2).then(|| memchr::memmem::Finder::new(&analyze::unit_bytes(units)).into_owned())
    };
    let prefix_finder = finder(&info.prefix);
    let required_finder = finder(&info.required);
    let finder8 = |units: &[u16]| {
        (units.len() >= 2 && crate::string::narrow_ok(units)).then(|| memchr::memmem::Finder::new(&units.iter().map(|&u| u as u8).collect::<Vec<u8>>()).into_owned())
    };
    let prefix_finder8 = finder8(&info.prefix);
    let required_finder8 = finder8(&info.required);
    Ok(Program {
        sets: c.sets.iter().map(ClassTable::new).collect(),
        insts,
        group_count: c.next_group,
        names: c.names,
        registers: c.registers,
        unicode,
        info,
        prefix_finder,
        required_finder,
        prefix_finder8,
        required_finder8,
        jit: Default::default(),
        jit_hits: Default::default(),
        jit_work: Default::default(),
    })
}

fn collect_names(d: &Disjunction<'_>, names: &mut Vec<(String, usize)>, counter: &mut usize) {
    for alt in d.body.iter() {
        for term in alt.body.iter() {
            collect_term_names(term, names, counter);
        }
    }
}

fn collect_term_names(t: &Term<'_>, names: &mut Vec<(String, usize)>, counter: &mut usize) {
    match t {
        Term::CapturingGroup(g) => {
            let index = *counter;
            *counter += 1;
            if let Some(n) = &g.name {
                names.push((n.as_str().to_string(), index));
            }
            collect_names(&g.body, names, counter);
        }
        Term::IgnoreGroup(g) => collect_names(&g.body, names, counter),
        Term::LookAroundAssertion(l) => collect_names(&l.body, names, counter),
        Term::Quantifier(q) => collect_term_names(&q.body, names, counter),
        _ => {}
    }
}

impl Compiler {
    fn emit(&mut self, i: Inst) -> usize {
        self.insts.push(i);
        self.insts.len() - 1
    }

    fn here(&self) -> usize {
        self.insts.len()
    }

    fn register(&mut self) -> usize {
        self.registers += 1;
        self.registers - 1
    }

    fn disjunction(&mut self, d: &Disjunction<'_>, back: bool) -> Result<(), String> {
        let count = d.body.len();
        let mut jumps = Vec::new();
        for (i, alt) in d.body.iter().enumerate() {
            if i + 1 < count {
                let split = self.emit(Inst::Split { first: 0, second: 0 });
                self.alternative(alt, back)?;
                jumps.push(self.emit(Inst::Jmp(0)));
                let next = self.here();
                self.insts[split] = Inst::Split { first: split + 1, second: next };
            } else {
                self.alternative(alt, back)?;
            }
        }
        let end = self.here();
        for j in jumps {
            self.insts[j] = Inst::Jmp(end);
        }
        Ok(())
    }

    fn alternative(&mut self, alt: &Alternative<'_>, back: bool) -> Result<(), String> {
        if back {
            let base = self.next_group;
            let counts: Vec<usize> = alt.body.iter().map(count_term_groups).collect();
            let total: usize = counts.iter().sum();
            for (i, t) in alt.body.iter().enumerate().rev() {
                self.next_group = base + counts[..i].iter().sum::<usize>();
                self.term(t, back)?;
            }
            self.next_group = base + total;
        } else {
            for t in alt.body.iter() {
                self.term(t, back)?;
            }
        }
        Ok(())
    }

    fn add_set(&mut self, set: CharSet) -> usize {
        self.sets.push(set);
        self.sets.len() - 1
    }

    fn class_inst(&mut self, set: CharSet, negate: bool, back: bool) {
        let set = if self.mode.ignore_case { casefold::fold(self.unicode).close(&set) } else { set };
        if !negate {
            if let Some(c) = set.single() {
                self.plain_char(c, back);
                return;
            }
        }
        let id = self.add_set(set);
        self.emit(Inst::Class { id, negate, back });
    }

    fn plain_char(&mut self, c: u32, back: bool) {
        if c <= 0xFFFF && !(self.unicode && (0xD800..0xE000).contains(&c)) {
            self.emit(Inst::Unit { u: c as u16, back });
        } else {
            self.emit(Inst::Char { c, back });
        }
    }

    fn term(&mut self, t: &Term<'_>, back: bool) -> Result<(), String> {
        match t {
            Term::BoundaryAssertion(b) => {
                let multiline = self.mode.multiline;
                let ic = self.mode.ignore_case && self.unicode;
                if matches!(
                    b.kind,
                    BoundaryAssertionKind::StartBuffer
                        | BoundaryAssertionKind::EndBuffer
                        | BoundaryAssertionKind::EndBufferOptionalNewline
                ) {
                    if self.unicode {
                        return Err("Invalid escape".to_string());
                    }
                    let literal = match b.kind {
                        BoundaryAssertionKind::StartBuffer => 'A',
                        BoundaryAssertionKind::EndBuffer => 'z',
                        _ => 'Z',
                    };
                    self.character(literal as u32, back);
                    return Ok(());
                }
                match b.kind {
                    BoundaryAssertionKind::Start => self.emit(Inst::Bol { multiline }),
                    BoundaryAssertionKind::End => self.emit(Inst::Eol { multiline }),
                    BoundaryAssertionKind::Boundary => self.emit(Inst::WordBoundary { negate: false, ic }),
                    BoundaryAssertionKind::NegativeBoundary => self.emit(Inst::WordBoundary { negate: true, ic }),
                    BoundaryAssertionKind::StartBuffer => self.emit(Inst::Bol { multiline: false }),
                    BoundaryAssertionKind::EndBuffer | BoundaryAssertionKind::EndBufferOptionalNewline => {
                        self.emit(Inst::Eol { multiline: false })
                    }
                };
            }
            Term::LookAroundAssertion(l) => {
                let ahead =
                    matches!(l.kind, LookAroundAssertionKind::Lookahead | LookAroundAssertionKind::NegativeLookahead);
                let negate = matches!(
                    l.kind,
                    LookAroundAssertionKind::NegativeLookahead | LookAroundAssertionKind::NegativeLookbehind
                );
                let at = self.emit(Inst::Look { ahead, negate, end: 0 });
                self.disjunction(&l.body, !ahead)?;
                self.emit(Inst::LookEnd);
                let end = self.here();
                self.insts[at] = Inst::Look { ahead, negate, end };
            }
            Term::Quantifier(q) => self.quantifier(q, back)?,
            Term::Character(c) => self.character(real(c.value), back),
            Term::Dot(_) => {
                let dot_all = self.mode.dot_all;
                self.emit(Inst::Any { dot_all, back });
            }
            Term::CharacterClassEscape(e) => {
                let (set, negate) = escape_set(e.kind, false);
                self.class_inst(set, negate, back);
            }
            Term::UnicodePropertyEscape(p) => {
                let mut set = props::property(p.name.as_str(), p.value.as_ref().map(|v| v.as_str()), self.sets_mode)?;
                if p.negative {
                    set.chars = set.chars.negate();
                }
                self.class_alternatives(set, false, back);
            }
            Term::CharacterClass(c) => {
                let set = self.class_set(c)?;
                self.class_alternatives(set, c.negative, back);
            }
            Term::CapturingGroup(g) => {
                let index = self.next_group;
                self.next_group += 1;
                let (open, close) = if back { (2 * index + 1, 2 * index) } else { (2 * index, 2 * index + 1) };
                self.emit(Inst::Save(open));
                self.disjunction(&g.body, back)?;
                self.emit(Inst::Save(close));
            }
            Term::IgnoreGroup(g) => {
                let saved = self.mode;
                if let Some(m) = &g.modifiers {
                    apply_modifiers(&mut self.mode, m.enabling, true);
                    apply_modifiers(&mut self.mode, m.disabling, false);
                }
                self.disjunction(&g.body, back)?;
                self.mode = saved;
            }
            Term::IndexedReference(r) => {
                let ic = self.mode.ignore_case;
                self.emit(Inst::BackRef { groups: vec![r.index as usize], ic, back });
            }
            Term::NamedReference(r) => {
                let groups: Vec<usize> =
                    self.names.iter().filter(|(n, _)| n == r.name.as_str()).map(|(_, i)| *i).collect();
                if groups.is_empty() {
                    return Err(format!("Invalid named reference: {}", r.name.as_str()));
                }
                let ic = self.mode.ignore_case;
                self.emit(Inst::BackRef { groups, ic, back });
            }
        }
        Ok(())
    }

    fn character(&mut self, value: u32, back: bool) {
        if self.mode.ignore_case {
            if let Some(vs) = casefold::fold(self.unicode).variants(value) {
                let unit = |c: u32| c <= 0xFFFF && !(self.unicode && (0xD800..0xE000).contains(&c));
                if vs.len() == 2 && unit(vs[0]) && unit(vs[1]) {
                    self.emit(Inst::Unit2 { a: vs[0] as u16, b: vs[1] as u16, back });
                } else {
                    let ranges: Vec<(u32, u32)> = vs.iter().map(|&v| (v, v)).collect();
                    let id = self.add_set(CharSet::from_ranges(&ranges));
                    self.emit(Inst::Class { id, negate: false, back });
                }
                return;
            }
        }
        self.plain_char(value, back);
    }

    fn quantifier(&mut self, q: &Quantifier<'_>, back: bool) -> Result<(), String> {
        let first_group = self.next_group;
        if q.max == Some(0) {
            let mut scratch = Compiler {
                insts: Vec::new(),
                sets: Vec::new(),
                mode: self.mode,
                unicode: self.unicode,
                sets_mode: self.sets_mode,
                next_group: self.next_group,
                names: self.names.clone(),
                registers: 0,
            };
            scratch.term(&q.body, back)?;
            self.next_group = scratch.next_group;
            return Ok(());
        }
        if q.greedy && !back {
            let at = self.emit(Inst::Repeat { min: q.min, max: q.max, possessive: false, cont: None });
            self.term(&q.body, back)?;
            let simple = self.insts.len() == at + 2
                && self.next_group == first_group
                && matches!(
                    self.insts[at + 1],
                    Inst::Unit { .. } | Inst::Unit2 { .. } | Inst::Char { .. } | Inst::Any { .. } | Inst::Class { .. }
                );
            if simple {
                return Ok(());
            }
            self.insts.truncate(at);
            self.next_group = first_group;
        }
        let counter = self.register();
        let pos_reg = self.register();
        self.emit(Inst::SetCounter { reg: counter });
        let head = self.emit(Inst::Loop { counter, min: q.min, max: q.max, greedy: q.greedy, exit: 0 });
        self.emit(Inst::SetPos { reg: pos_reg });
        let reset_at = self.emit(Inst::ResetCaps { from: 0, to: 0 });
        self.term(&q.body, back)?;
        self.insts[reset_at] = Inst::ResetCaps { from: first_group, to: self.next_group };
        self.emit(Inst::LoopEnd { counter, pos_reg, min: q.min, head });
        let exit = self.here();
        self.insts[head] = Inst::Loop { counter, min: q.min, max: q.max, greedy: q.greedy, exit };
        Ok(())
    }

    fn class_alternatives(&mut self, set: ClassSet, negate: bool, back: bool) {
        if negate || set.strings.is_empty() {
            self.class_inst(set.chars, negate, back);
            return;
        }
        let mut strings = set.strings;
        strings.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let has_empty = strings.last().is_some_and(|s| s.is_empty());
        if has_empty {
            strings.pop();
        }
        let mut count = strings.len() + usize::from(!set.chars.is_empty()) + usize::from(has_empty);
        let mut jumps = Vec::new();
        let mut branch = |this: &mut Compiler, emit: &mut dyn FnMut(&mut Compiler)| {
            count -= 1;
            if count > 0 {
                let split = this.emit(Inst::Split { first: 0, second: 0 });
                emit(this);
                jumps.push(this.emit(Inst::Jmp(0)));
                let next = this.here();
                this.insts[split] = Inst::Split { first: split + 1, second: next };
            } else {
                emit(this);
            }
        };
        for s in strings {
            branch(self, &mut |c: &mut Compiler| {
                if back {
                    s.iter().rev().for_each(|&cp| c.character(cp, true));
                } else {
                    s.iter().for_each(|&cp| c.character(cp, false));
                }
            });
        }
        if !set.chars.is_empty() {
            let chars = set.chars.clone();
            branch(self, &mut |c: &mut Compiler| c.class_inst(chars.clone(), false, back));
        }
        if has_empty {
            branch(self, &mut |_: &mut Compiler| {});
        }
        let end = self.here();
        for j in jumps {
            self.insts[j] = Inst::Jmp(end);
        }
    }

    fn class_set(&mut self, c: &CharacterClass<'_>) -> Result<ClassSet, String> {
        let mut result: Option<ClassSet> = None;
        for item in c.body.iter() {
            let set = self.class_item(item)?;
            result = Some(match (result, c.kind) {
                (None, _) => set,
                (Some(acc), CharacterClassContentsKind::Union) => acc.union(&set),
                (Some(acc), CharacterClassContentsKind::Intersection) => acc.intersect(&set),
                (Some(acc), CharacterClassContentsKind::Subtraction) => acc.subtract(&set),
            });
        }
        Ok(result.unwrap_or_default())
    }

    fn class_item(&mut self, item: &CharacterClassContents<'_>) -> Result<ClassSet, String> {
        Ok(match item {
            CharacterClassContents::CharacterClassRange(r) => {
                if real(r.min.value) > real(r.max.value) {
                    return Err("Range out of order in character class".into());
                }
                ClassSet::from_chars(CharSet::from_ranges(&[(real(r.min.value), real(r.max.value))]))
            }
            CharacterClassContents::CharacterClassEscape(e) => {
                let (set, negate) = escape_set(e.kind, self.mode.ignore_case && self.unicode);
                ClassSet::from_chars(if negate { set.negate() } else { set })
            }
            CharacterClassContents::UnicodePropertyEscape(p) => {
                let set = props::property(p.name.as_str(), p.value.as_ref().map(|v| v.as_str()), self.sets_mode)?;
                if p.negative {
                    set.negate()
                } else {
                    set
                }
            }
            CharacterClassContents::Character(c) => ClassSet::from_chars(CharSet::from_ranges(&[(real(c.value), real(c.value))])),
            CharacterClassContents::NestedCharacterClass(n) => {
                let set = self.class_set(n)?;
                if n.negative {
                    set.negate()
                } else {
                    set
                }
            }
            CharacterClassContents::ClassStringDisjunction(d) => {
                let mut set = ClassSet::default();
                for s in d.body.iter() {
                    set.add_string(s.body.iter().map(|c| real(c.value)).collect());
                }
                set
            }
        })
    }
}

fn apply_modifiers(mode: &mut Mode, m: Modifier, on: bool) {
    if m.contains(Modifier::I) {
        mode.ignore_case = on;
    }
    if m.contains(Modifier::M) {
        mode.multiline = on;
    }
    if m.contains(Modifier::S) {
        mode.dot_all = on;
    }
}

fn escape_set(kind: CharacterClassEscapeKind, unicode_ic: bool) -> (CharSet, bool) {
    let word = || {
        let w = charset::word();
        if unicode_ic {
            w.union(&CharSet::from_ranges(&[(0x17F, 0x17F), (0x212A, 0x212A)]))
        } else {
            w
        }
    };
    match kind {
        CharacterClassEscapeKind::D => (charset::digits(), false),
        CharacterClassEscapeKind::NegativeD => (charset::digits(), true),
        CharacterClassEscapeKind::S => (charset::space(), false),
        CharacterClassEscapeKind::NegativeS => (charset::space(), true),
        CharacterClassEscapeKind::W => (word(), false),
        CharacterClassEscapeKind::NegativeW => (word(), true),
    }
}

fn count_term_groups(t: &Term<'_>) -> usize {
    match t {
        Term::CapturingGroup(g) => 1 + count_disjunction_groups(&g.body),
        Term::IgnoreGroup(g) => count_disjunction_groups(&g.body),
        Term::LookAroundAssertion(l) => count_disjunction_groups(&l.body),
        Term::Quantifier(q) => count_term_groups(&q.body),
        _ => 0,
    }
}

fn count_disjunction_groups(d: &Disjunction<'_>) -> usize {
    d.body.iter().map(|a| a.body.iter().map(count_term_groups).sum::<usize>()).sum()
}
