// Ported from JavaScriptCore b3/air/opcode_generator.rb, BSD-2-Clause, Copyright Apple Inc.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

#[derive(Clone)]
struct Token {
    line: usize,
    string: String,
}

#[derive(Clone)]
struct SigArg {
    role: String,
    bank: String,
    width: String,
}

#[derive(Clone)]
struct Kind {
    name: String,
    custom: bool,
}

#[derive(Clone)]
struct Form {
    kinds: Vec<Kind>,
    alt_name: Option<String>,
    archs: Option<Vec<String>>,
}

#[derive(Clone)]
struct Overload {
    signature: Vec<SigArg>,
    forms: Vec<Form>,
}

#[derive(Default, Clone)]
struct Attributes {
    branch: bool,
    terminal: bool,
    effects: bool,
    ret: bool,
    nocode: bool,
    defines_flags: bool,
    uses_flags: bool,
    preserves_flags: Option<&'static str>,
    accesses_memory_first: bool,
    may_fault: bool,
}

#[derive(Clone)]
struct Opcode {
    name: String,
    custom: bool,
    attributes: Attributes,
    overloads: Vec<Overload>,
}

impl Opcode {
    fn masm_name(&self) -> String {
        let mut c = self.name.chars();
        let first = c.next().unwrap().to_ascii_lowercase();
        std::iter::once(first).chain(c).collect()
    }
}

fn arg_kinds(kind: &str) -> Vec<&str> {
    if kind == "Addr" {
        vec!["Addr", "Stack", "CallArg"]
    } else {
        vec![kind]
    }
}

fn role_code(role: &str) -> &'static str {
    match role {
        "U" => "Use",
        "D" => "Def",
        "ZD" => "ZDef",
        "UD" => "UseDef",
        "UZD" => "UseZDef",
        "UA" => "UseAddr",
        "S" => "Scratch",
        "ED" => "EarlyDef",
        "EZD" => "EarlyZDef",
        "LU" => "LateUse",
        _ => panic!("bad role {role}"),
    }
}

fn role_index(role: &str) -> u8 {
    match role_code(role) {
        "Use" => 0,
        "LateUse" => 2,
        "Def" => 4,
        "ZDef" => 5,
        "UseDef" => 6,
        "UseZDef" => 7,
        "EarlyDef" => 8,
        "EarlyZDef" => 9,
        "Scratch" => 10,
        "UseAddr" => 11,
        _ => unreachable!(),
    }
}

fn width_code(width: &str) -> String {
    if width == "Ptr" {
        "pointer_width()".to_string()
    } else {
        format!("Width::W{width}")
    }
}

fn encode_width(width: &str) -> u8 {
    match width {
        "8" => 1,
        "16" => 2,
        "32" => 3,
        "64" | "Ptr" => 4,
        "128" => 5,
        _ => panic!("bad width"),
    }
}

fn lex(s: &str) -> Vec<Token> {
    let mut result = Vec::new();
    let mut line = 1;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'\n' {
            line += 1;
            i += 1;
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            result.push(Token { line, string: s[start..i].to_string() });
        } else if c == b' ' || c == b'\t' || c == b'\r' {
            i += 1;
        } else if c == b',' || c == b':' || c == b'*' || c == b'/' {
            result.push(Token { line, string: (c as char).to_string() });
            i += 1;
        } else {
            panic!("Lexer error at line {line}, unexpected sequence {:?}", &s[i..(i + 20).min(s.len())]);
        }
    }
    result
}

fn is_role(t: &str) -> bool {
    matches!(t, "U" | "D" | "UD" | "ZD" | "UZD" | "UA" | "S" | "ED" | "EZD" | "LU")
}

fn is_gf(t: &str) -> bool {
    matches!(t, "G" | "F")
}

fn is_kind(t: &str) -> bool {
    matches!(
        t,
        "Tmp" | "Imm" | "BigImm" | "BitImm" | "BitImm64" | "FPImm32" | "FPImm64" | "FPImm128" | "ZeroReg"
            | "SimpleAddr" | "Addr" | "ExtendedOffsetAddr" | "Index" | "PreIndex" | "PostIndex" | "RelCond"
            | "ResCond" | "DoubleCond" | "StatusCond" | "SIMDInfo"
    )
}

fn is_arch(t: &str) -> bool {
    matches!(t, "x86_64_avx" | "x86_64" | "arm64e" | "arm64_lse" | "arm64_sha3" | "arm64" | "64")
}

fn is_width(t: &str) -> bool {
    matches!(t, "8" | "16" | "32" | "64" | "Ptr" | "128")
}

fn is_keyword(t: &str) -> bool {
    is_role(t) || is_gf(t) || is_kind(t) || is_arch(t) || is_width(t) || t == "custom" || t == "as"
}

fn is_identifier(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') && !is_keyword(t)
}

struct Parser {
    tokens: Vec<Token>,
    idx: usize,
    last_archs: Option<Vec<String>>,
}

impl Parser {
    fn token(&self) -> Option<&str> {
        self.tokens.get(self.idx).map(|t| t.string.as_str())
    }

    fn is(&self, s: &str) -> bool {
        self.token() == Some(s)
    }

    fn parse_error(&self, comment: &str) -> ! {
        match self.tokens.get(self.idx) {
            Some(t) => panic!("Parse error: {:?} at line {}: {comment}", t.string, t.line),
            None => panic!("Parse error at end of file: {comment}"),
        }
    }

    fn advance(&mut self) {
        self.idx += 1;
    }

    fn consume(&mut self, s: &str) {
        if !self.is(s) {
            self.parse_error(&format!("Expected {s}"));
        }
        self.advance();
    }

    fn consume_with(&mut self, pred: fn(&str) -> bool, what: &str) -> String {
        let t = self.token().unwrap_or("").to_string();
        if !pred(&t) {
            self.parse_error(what);
        }
        self.advance();
        t
    }

    fn parse_archs(&mut self) {
        if !self.token().map_or(false, is_arch) {
            return;
        }
        let mut result = Vec::new();
        while let Some(t) = self.token().filter(|t| is_arch(t)) {
            match t {
                "x86_64" => result.push("X86_64".to_string()),
                "x86_64_avx" => result.push("X86_64_AVX".to_string()),
                "arm64" => result.push("ARM64".to_string()),
                "arm64e" => result.push("ARM64E".to_string()),
                "arm64_lse" => result.push("ARM64_LSE".to_string()),
                "arm64_sha3" => result.push("ARM64_SHA3".to_string()),
                "64" => {
                    result.push("X86_64".to_string());
                    result.push("ARM64".to_string());
                }
                _ => unreachable!(),
            }
            self.advance();
        }
        self.consume(":");
        self.last_archs = Some(result);
    }

    fn consume_archs(&mut self) -> Option<Vec<String>> {
        self.last_archs.take()
    }

    fn intersect_archs(left: &Option<Vec<String>>, right: &Option<Vec<String>>) -> Option<Vec<String>> {
        match (left, right) {
            (l, None) => l.clone(),
            (None, r) => r.clone(),
            (Some(l), Some(r)) => Some(l.iter().filter(|v| r.contains(v)).cloned().collect()),
        }
    }

    fn parse(&mut self) -> Vec<Opcode> {
        let mut result: Vec<Opcode> = Vec::new();
        let find = |result: &Vec<Opcode>, name: &str| result.iter().position(|o| o.name == name);
        loop {
            if self.idx >= self.tokens.len() {
                break;
            }
            if self.is("custom") {
                self.consume("custom");
                let name = self.consume_with(is_identifier, "Expected identifier");
                if find(&result, &name).is_some() {
                    self.parse_error("Cannot overload a custom opcode");
                }
                result.push(Opcode { name, custom: true, attributes: Attributes::default(), overloads: Vec::new() });
                continue;
            }
            self.parse_archs();
            let opcode_archs = self.consume_archs();
            let name = self.consume_with(is_identifier, "Expected identifier");
            let index = match find(&result, &name) {
                Some(i) => {
                    if result[i].custom {
                        self.parse_error("Cannot overload a custom opcode");
                    }
                    i
                }
                None => {
                    result.push(Opcode { name, custom: false, attributes: Attributes::default(), overloads: Vec::new() });
                    result.len() - 1
                }
            };

            let mut signature = Vec::new();
            let mut forms = Vec::new();
            if self.token().map_or(false, is_role) {
                loop {
                    let role = self.consume_with(is_role, "Expected role (U, D, UD, ZD, UZD, UA, or S)");
                    self.consume(":");
                    let bank = self.consume_with(is_gf, "Expected bank (G or F)");
                    self.consume(":");
                    let width = self.consume_with(is_width, "Expected width (8, 16, 32, 64, or 128)");
                    signature.push(SigArg { role, bank, width });
                    if !self.is(",") {
                        break;
                    }
                    self.consume(",");
                }
            }

            while self.is("/") {
                self.consume("/");
                let attrs = &mut result[index].attributes;
                match self.token().unwrap_or("") {
                    "branch" => {
                        attrs.branch = true;
                        attrs.terminal = true;
                    }
                    "terminal" => attrs.terminal = true,
                    "effects" => attrs.effects = true,
                    "return" => {
                        attrs.ret = true;
                        attrs.terminal = true;
                    }
                    "nocode" => attrs.nocode = true,
                    "definesFlags" => attrs.defines_flags = true,
                    "usesFlags" => attrs.uses_flags = true,
                    "preservesFlags" | "preservesFlagsOnARM64" => {
                        let archs = if self.is("preservesFlags") { "everywhere" } else { "arm64" };
                        if let Some(previous) = attrs.preserves_flags {
                            if previous != archs {
                                self.parse_error("Conflicting directives on preserving flags");
                            }
                        }
                        result[index].attributes.preserves_flags = Some(archs);
                    }
                    "accessesMemoryFirst" => attrs.accesses_memory_first = true,
                    "mayFault" => attrs.may_fault = true,
                    _ => self.parse_error("Bad / directive"),
                }
                self.advance();
            }

            let attrs = result[index].attributes.clone();
            if attrs.nocode {
                if !signature.is_empty() {
                    self.parse_error("/nocode opcode cannot take arguments");
                }
                if attrs.terminal {
                    self.parse_error("/nocode opcode cannot be a terminal");
                }
                if opcode_archs.is_some() {
                    self.parse_error("/nocode opcode cannot be restricted to an architecture");
                }
            }
            if (attrs.defines_flags || attrs.uses_flags) && !attrs.effects {
                self.parse_error("/definesFlags and /usesFlags need /effects");
            }
            if attrs.defines_flags && attrs.preserves_flags.is_some() {
                self.parse_error("An opcode cannot define and preserve the flags");
            }

            self.parse_archs();
            if self.token().map_or(false, is_kind) {
                loop {
                    let mut kinds: Vec<Kind> = Vec::new();
                    let mut alt_name = None;
                    let form_archs = self.consume_archs();
                    loop {
                        let k = self.consume_with(is_kind, "Expected kind");
                        kinds.push(Kind { name: k, custom: false });
                        if self.is("*") {
                            if kinds.last().unwrap().name != "Tmp" {
                                self.parse_error("Can only apply * to Tmp");
                            }
                            kinds.last_mut().unwrap().custom = true;
                            self.consume("*");
                        }
                        if !self.is(",") {
                            break;
                        }
                        self.consume(",");
                    }
                    if self.is("as") {
                        self.consume("as");
                        alt_name = Some(self.consume_with(is_identifier, "Expected identifier"));
                    }
                    if kinds.len() != signature.len() {
                        self.parse_error("Form has wrong number of arguments for overload");
                    }
                    for (i, kind) in kinds.iter().enumerate() {
                        let n = kind.name.as_str();
                        if matches!(n, "Imm" | "BigImm" | "BitImm" | "BitImm64") {
                            if signature[i].role != "U" {
                                self.parse_error("Form has an immediate for a non-use argument");
                            }
                            if signature[i].bank != "G" {
                                self.parse_error("Form has an immediate for a non-general-purpose argument");
                            }
                        }
                        if matches!(n, "FPImm32" | "FPImm64" | "FPImm128") {
                            if signature[i].role != "U" {
                                self.parse_error("Form has an immediate for a non-use argument");
                            }
                            if signature[i].bank != "F" {
                                self.parse_error("Form has an immediate for a non-floating-point-purpose argument");
                            }
                        }
                        if n == "ZeroReg" {
                            if signature[i].role != "U" {
                                self.parse_error("Zero immediate must be a use argument");
                            }
                            if signature[i].bank != "G" {
                                self.parse_error("Zero immediate must be a general-purpose argument");
                            }
                        }
                    }
                    forms.push(Form { kinds, alt_name, archs: Self::intersect_archs(&opcode_archs, &form_archs) });
                    self.parse_archs();
                    if !self.token().map_or(false, is_kind) {
                        break;
                    }
                }
            }

            if signature.is_empty() {
                assert!(forms.is_empty());
                forms.push(Form { kinds: Vec::new(), alt_name: None, archs: opcode_archs.clone() });
            }
            result[index].overloads.push(Overload { signature, forms });
        }
        result
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Speed {
    Safe,
    Fast,
}

struct Gen {
    target: &'static str,
}

impl Gen {
    fn runtime_arch(arch: &str) -> Option<(&'static str, &'static str)> {
        match arch {
            "ARM64_LSE" => Some(("ARM64", "supports_lse")),
            "ARM64_SHA3" => Some(("ARM64", "supports_sha3")),
            "X86_64_AVX" => Some(("X86_64", "supports_avx")),
            _ => None,
        }
    }

    fn begin_archs(&self, out: &mut String, archs: &Option<Vec<String>>) -> Option<bool> {
        let archs = archs.as_ref()?;
        if archs.is_empty() {
            return Some(false);
        }
        let compile_time: Vec<&str> = archs
            .iter()
            .map(|a| Self::runtime_arch(a).map(|(c, _)| c).unwrap_or(a.as_str()))
            .collect();
        if !compile_time.contains(&self.target) {
            return Some(false);
        }
        let mut conds = Vec::new();
        let mut always = false;
        for arch in archs {
            if let Some((c, q)) = Self::runtime_arch(arch) {
                if c == self.target {
                    conds.push(format!("features.{q}()"));
                }
            } else if arch == self.target {
                always = true;
            }
        }
        if always || conds.is_empty() {
            out.push_str("{\n");
        } else {
            let _ = writeln!(out, "if {} {{", conds.join(" || "));
        }
        Some(true)
    }

    fn end_archs(out: &mut String, began: Option<bool>) {
        if began == Some(true) {
            out.push_str("}\n");
        }
    }

    fn archs_enabled(&self, archs: &Option<Vec<String>>) -> bool {
        match archs {
            None => true,
            Some(a) => {
                !a.is_empty() && a.iter().any(|x| Self::runtime_arch(x).map(|(c, _)| c).unwrap_or(x.as_str()) == self.target)
            }
        }
    }
}

fn match_forms(
    out: &mut String,
    speed: Speed,
    forms: &[&Form],
    column: usize,
    getter: &dyn Fn(usize) -> String,
    filter: &dyn Fn(&[&Form]) -> bool,
    callback: &mut dyn FnMut(&mut String, &Form),
) {
    if forms.is_empty() {
        return;
    }
    if filter(forms) {
        return;
    }
    if column >= forms[0].kinds.len() {
        assert!(forms.len() == 1, "Did not reduce to one form");
        callback(out, forms[0]);
        return;
    }
    let mut groups: Vec<(String, Vec<&Form>)> = Vec::new();
    for form in forms {
        let kind = form.kinds[column].name.clone();
        match groups.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, v)) => v.push(form),
            None => groups.push((kind, vec![form])),
        }
    }
    if speed == Speed::Fast && groups.len() == 1 {
        match_forms(out, speed, forms, column + 1, getter, filter, callback);
        return;
    }
    let _ = writeln!(out, "match {} {{", getter(column));
    for (key, value) in &groups {
        let pats: Vec<String> = arg_kinds(key).iter().map(|k| format!("ArgKind::{k}")).collect();
        let _ = writeln!(out, "{} => {{", pats.join(" | "));
        match_forms(out, speed, value, column + 1, getter, filter, callback);
        out.push_str("}\n");
    }
    out.push_str("_ => {}\n}\n");
}

fn match_inst_overload(
    out: &mut String,
    speed: Speed,
    opcodes: &[Opcode],
    body: &mut dyn FnMut(&mut String, &Opcode, Option<&Overload>),
) {
    out.push_str("match self.kind.opcode {\n");
    for opcode in opcodes {
        let _ = writeln!(out, "Opcode::{} => {{", opcode.name);
        if opcode.custom {
            body(out, opcode, None);
        } else {
            let need_switch = opcode.overloads.len() != 1 || speed == Speed::Safe;
            if need_switch {
                out.push_str("match args.len() {\n");
            }
            for overload in &opcode.overloads {
                if need_switch {
                    let _ = writeln!(out, "{} => {{", overload.signature.len());
                }
                body(out, opcode, Some(overload));
                if need_switch {
                    out.push_str("}\n");
                }
            }
            if need_switch {
                out.push_str("_ => {}\n}\n");
            }
        }
        out.push_str("}\n");
    }
    out.push_str("}\n");
}

fn match_inst_overload_form(
    out: &mut String,
    speed: Speed,
    opcodes: &[Opcode],
    body: &mut dyn FnMut(&mut String, &Opcode, Option<&Overload>, Option<&Form>),
) {
    match_inst_overload(out, speed, opcodes, &mut |out, opcode, overload| {
        if opcode.custom {
            body(out, opcode, None, None);
            return;
        }
        let overload = overload.unwrap();
        let forms: Vec<&Form> = overload.forms.iter().collect();
        let getter = |i: usize| format!("args[{i}].kind()");
        match_forms(out, speed, &forms, 0, &getter, &|_| false, &mut |out, form| {
            body(out, opcode, Some(overload), Some(form));
        });
    });
}

fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                let prev = chars[i - 1];
                let next_lower = chars.get(i + 1).map_or(false, |n| n.is_ascii_lowercase());
                if prev.is_ascii_lowercase() || prev.is_ascii_digit() || (prev.is_ascii_uppercase() && next_lower) {
                    out.push('_');
                }
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn escape_keyword(name: String) -> String {
    const KEYWORDS: &[&str] = &[
        "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl",
        "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct",
        "super", "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract",
        "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try",
    ];
    if KEYWORDS.contains(&name.as_str()) {
        name + "_"
    } else {
        name
    }
}

fn param_type(kind: &str, bank: &str) -> (&'static str, &'static str, String) {
    match kind {
        "Tmp" if bank == "G" => ("r", "RegisterID", "gpr()".into()),
        "Tmp" => ("f", "FPRegisterID", "fpr()".into()),
        "Imm" | "BitImm" | "FPImm32" => ("i32", "TrustedImm32", "as_trusted_imm32()".into()),
        "BigImm" => ("i64", "TrustedImm64", "as_trusted_big_imm()".into()),
        "BitImm64" | "FPImm64" => ("i64", "TrustedImm64", "as_trusted_imm64()".into()),
        "FPImm128" => ("v128", "V128", "as_v128()".into()),
        "ZeroReg" => ("r", "RegisterID", "as_zero_reg()".into()),
        "SimpleAddr" | "Addr" | "ExtendedOffsetAddr" => ("a", "Address", "as_address()".into()),
        "Index" => ("bi", "BaseIndex", "as_base_index()".into()),
        "PreIndex" => ("pre", "PreIndexAddress", "as_pre_index_address()".into()),
        "PostIndex" => ("post", "PostIndexAddress", "as_post_index_address()".into()),
        "RelCond" => ("rc", "RelationalCondition", "as_relational_condition()".into()),
        "ResCond" => ("res", "ResultCondition", "as_result_condition()".into()),
        "DoubleCond" => ("dc", "DoubleCondition", "as_double_condition()".into()),
        "StatusCond" => ("sc", "StatusCondition", "as_status_condition()".into()),
        "SIMDInfo" => ("simd", "SimdInfo", "simd_info()".into()),
        _ => panic!("bad kind {kind}"),
    }
}

struct MasmMethod {
    base: String,
    tags: Vec<&'static str>,
    types: Vec<&'static str>,
    branch: bool,
}

fn method_signatures(gen: &Gen, opcodes: &[Opcode]) -> Vec<MasmMethod> {
    let mut result: Vec<MasmMethod> = Vec::new();
    for opcode in opcodes {
        if opcode.custom || opcode.attributes.nocode {
            continue;
        }
        for overload in &opcode.overloads {
            for form in &overload.forms {
                if !gen.archs_enabled(&form.archs) {
                    continue;
                }
                let base = escape_keyword(snake(form.alt_name.as_deref().unwrap_or(&opcode.masm_name())));
                let mut tags = Vec::new();
                let mut types = Vec::new();
                for (i, kind) in form.kinds.iter().enumerate() {
                    let (tag, ty, _) = param_type(&kind.name, &overload.signature[i].bank);
                    tags.push(tag);
                    types.push(ty);
                }
                if result.iter().any(|m| m.base == base && m.tags == tags) {
                    let m = result.iter().find(|m| m.base == base && m.tags == tags).unwrap();
                    assert!(m.branch == opcode.attributes.branch, "conflicting return for {base}");
                    continue;
                }
                result.push(MasmMethod { base, tags, types, branch: opcode.attributes.branch });
            }
        }
    }
    result
}

fn method_name(methods: &[MasmMethod], base: &str, tags: &[&str]) -> String {
    let overloaded = methods.iter().filter(|m| m.base == base).count() > 1;
    if !overloaded || tags.is_empty() {
        base.to_string()
    } else {
        format!("{}_{}", base.trim_end_matches('_'), tags.join("_"))
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let opcodes_path = manifest.join("AirOpcode.opcodes");
    println!("cargo:rerun-if-changed={}", opcodes_path.display());
    println!("cargo:rerun-if-changed=build.rs");
    let target = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "ARM64",
        _ => "X86_64",
    };
    let gen = Gen { target };
    let data = std::fs::read_to_string(&opcodes_path).unwrap();
    let mut parser = Parser { tokens: lex(&data), idx: 0, last_archs: None };
    let opcodes = parser.parse();

    let mut out = String::new();
    out.push_str("#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]\n#[repr(u16)]\npub enum Opcode {\n#[default]\n");
    for o in &opcodes {
        let _ = writeln!(out, "{},", o.name);
    }
    out.push_str("}\n");
    let _ = writeln!(out, "pub const NUM_OPCODES: usize = {};", opcodes.len());
    out.push_str("pub static OPCODE_NAMES: [&str; NUM_OPCODES] = [\n");
    for o in &opcodes {
        let _ = writeln!(out, "\"{}\",", o.name);
    }
    out.push_str("];\n");
    out.push_str("pub static ALL_OPCODES: [Opcode; NUM_OPCODES] = [\n");
    for o in &opcodes {
        let _ = writeln!(out, "Opcode::{},", o.name);
    }
    out.push_str("];\n");

    let max_operands = opcodes
        .iter()
        .filter(|o| !o.custom)
        .flat_map(|o| o.overloads.iter().map(|ov| ov.signature.len()))
        .max()
        .unwrap_or(0);
    let form_table_width = (max_operands + 1) * max_operands / 2;
    let _ = writeln!(out, "pub const MAX_NUM_OPERANDS: usize = {max_operands};");
    let _ = writeln!(out, "pub const FORM_TABLE_WIDTH: usize = {form_table_width};");
    let _ = writeln!(out, "pub static G_FORM_TABLE: [u8; {}] = [", opcodes.len() * form_table_width);
    for o in &opcodes {
        let mut by_len: Vec<Option<&Overload>> = vec![None; max_operands + 1];
        if !o.custom {
            for ov in &o.overloads {
                by_len[ov.signature.len()] = Some(ov);
            }
        }
        for n in 0..=max_operands {
            for i in 0..n {
                match by_len[n] {
                    Some(ov) => {
                        let a = &ov.signature[i];
                        let bank = if a.bank == "G" { 0 } else { 1 };
                        let v = role_index(&a.role) | (bank << 4) | (encode_width(&a.width) << 5);
                        let _ = write!(out, "{v},");
                    }
                    None => out.push_str("0,"),
                }
            }
        }
        out.push('\n');
    }
    out.push_str("];\n");

    let predicate = |out: &mut String, name: &str, pred: &dyn Fn(&Opcode) -> bool, arm64_extra: Option<&dyn Fn(&Opcode) -> bool>| {
        let mut names = Vec::new();
        for o in &opcodes {
            let mut yes = pred(o);
            if let Some(extra) = arm64_extra {
                if target == "ARM64" && extra(o) {
                    yes = true;
                }
            }
            if yes {
                names.push(format!("Opcode::{}", o.name));
            }
        }
        if names.is_empty() {
            let _ = writeln!(out, "pub fn {name}(_opcode: Opcode) -> bool {{\nfalse\n}}");
        } else {
            let _ = writeln!(out, "pub fn {name}(opcode: Opcode) -> bool {{\nmatches!(opcode, {})\n}}", names.join(" | "));
        }
    };
    predicate(&mut out, "is_definitely_terminal", &|o| o.attributes.terminal, None);
    predicate(&mut out, "is_return", &|o| o.attributes.ret, None);
    predicate(&mut out, "defines_flags", &|o| o.attributes.defines_flags, None);
    predicate(&mut out, "uses_flags", &|o| o.attributes.uses_flags, None);
    predicate(
        &mut out,
        "preserves_flags",
        &|o| o.attributes.preserves_flags == Some("everywhere"),
        Some(&|o: &Opcode| o.attributes.preserves_flags == Some("arm64")),
    );
    predicate(&mut out, "accesses_memory_first", &|o| o.attributes.accesses_memory_first, None);
    predicate(&mut out, "may_fault", &|o| o.attributes.may_fault, None);
    predicate(
        &mut out,
        "may_zero_extend_word",
        &|o| {
            !o.custom
                && o.overloads.iter().any(|ov| {
                    ov.signature.iter().any(|a| {
                        matches!(a.role.as_str(), "ZD" | "UZD" | "EZD") && a.bank == "G" && matches!(a.width.as_str(), "8" | "16" | "32")
                    })
                })
        },
        None,
    );

    let customs: Vec<String> = opcodes.iter().filter(|o| o.custom).map(|o| format!("Opcode::{}", o.name)).collect();
    let _ = writeln!(out, "pub fn is_custom(opcode: Opcode) -> bool {{\nmatches!(opcode, {})\n}}", customs.join(" | "));

    out.push_str("#[allow(unused_variables, unreachable_patterns, unreachable_code, clippy::all)]\npub fn is_valid_form_static(features: CpuFeatureSet, opcode: Opcode, kinds: &[ArgKind]) -> bool {\nmatch opcode {\n");
    for o in &opcodes {
        let _ = writeln!(out, "Opcode::{} => {{", o.name);
        if o.custom {
            let _ = writeln!(out, "return {}Custom::is_valid_form_static(kinds);", o.name);
        } else {
            out.push_str("match kinds.len() {\n");
            for ov in &o.overloads {
                let _ = writeln!(out, "{} => {{", ov.signature.len());
                let forms: Vec<&Form> = ov.forms.iter().collect();
                let getter = |i: usize| format!("kinds[{i}]");
                match_forms(&mut out, Speed::Safe, &forms, 0, &getter, &|_| false, &mut |out, form| {
                    for (i, a) in ov.signature.iter().enumerate() {
                        if a.role == "UA" {
                            let _ = writeln!(out, "if kinds[{i}] == ArgKind::Stack {{ return false; }}");
                        }
                    }
                    if !form.kinds.iter().any(|k| k.custom) {
                        let began = gen.begin_archs(out, &form.archs);
                        if began != Some(false) {
                            out.push_str("return true;\n");
                        }
                        Gen::end_archs(out, began);
                    }
                });
                out.push_str("}\n");
            }
            out.push_str("_ => {}\n}\n");
        }
        out.push_str("}\n");
    }
    out.push_str("}\nfalse\n}\n");

    let mut inst = String::new();
    inst.push_str("#[allow(unused_variables, unreachable_patterns, unreachable_code, unused_braces, clippy::all)]\nimpl Inst {\n");

    inst.push_str("pub(crate) fn for_each_arg_custom(&self, f: &mut dyn FnMut(usize, Role, Bank, Width)) {\nmatch self.kind.opcode {\n");
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::for_each_arg(self, f),", o.name);
    }
    inst.push_str("_ => panic!(\"Bad call to forEachArgCustom, not custom opcode: {:?}\", self.kind),\n}\n}\n");

    inst.push_str("pub fn is_valid_form(&self, features: CpuFeatureSet) -> bool {\nlet args = &self.args;\n");
    match_inst_overload_form(&mut inst, Speed::Safe, &opcodes, &mut |out, opcode, overload, form| {
        if opcode.custom {
            let _ = writeln!(out, "return {}Custom::is_valid_form(self);", opcode.name);
            return;
        }
        let overload = overload.unwrap();
        let form = form.unwrap();
        let began = gen.begin_archs(out, &form.archs);
        if began == Some(false) {
            return;
        }
        let mut needs_more = false;
        for (i, arg) in overload.signature.iter().enumerate() {
            let kind = &form.kinds[i];
            needs_more |= kind.custom;
            match kind.name.as_str() {
                "Tmp" => {
                    let _ = writeln!(out, "if !args[{i}].tmp().is_{}p() {{ return false; }}", if arg.bank == "G" { "g" } else { "f" });
                }
                "Imm" => {
                    let _ = writeln!(out, "if !Arg::is_valid_imm_form(args[{i}].value()) {{ return false; }}");
                }
                "BitImm" => {
                    let _ = writeln!(out, "if !Arg::is_valid_bit_imm_form(args[{i}].value()) {{ return false; }}");
                }
                "BitImm64" => {
                    let _ = writeln!(out, "if !Arg::is_valid_bit_imm64_form(args[{i}].value()) {{ return false; }}");
                }
                "FPImm32" => {
                    let _ = writeln!(out, "if !Arg::is_valid_fp_imm32_form(args[{i}].value()) {{ return false; }}");
                }
                "FPImm64" => {
                    let _ = writeln!(out, "if !Arg::is_valid_fp_imm64_form(args[{i}].value()) {{ return false; }}");
                }
                "FPImm128" => {
                    let _ = writeln!(out, "if !Arg::is_valid_fp_imm128_form(args[{i}].as_v128()) {{ return false; }}");
                }
                "SimpleAddr" => {
                    let _ = writeln!(out, "if !args[{i}].ptr().is_gp() {{ return false; }}");
                }
                "Addr" => {
                    if arg.role == "UA" {
                        let _ = writeln!(out, "if args[{i}].is_stack() && args[{i}].stack_slot_is_spill() {{ return false; }}");
                    }
                    let _ = writeln!(out, "if !Arg::is_valid_addr_form(self.kind.opcode, args[{i}].offset() as i64, None) {{ return false; }}");
                }
                "ExtendedOffsetAddr" => {
                    if arg.role == "UA" {
                        let _ = writeln!(out, "if args[{i}].is_stack() && args[{i}].stack_slot_is_spill() {{ return false; }}");
                    }
                }
                "Index" => {
                    let _ = writeln!(
                        out,
                        "if !Arg::is_valid_index_form(args[{i}].scale(), args[{i}].offset() as i64, Some({})) {{ return false; }}",
                        width_code(&arg.width)
                    );
                }
                "PreIndex" | "PostIndex" => {
                    let _ = writeln!(out, "if !Arg::is_valid_increment_index_form(args[{i}].offset() as i64) {{ return false; }}");
                }
                "BigImm" | "RelCond" | "ResCond" | "DoubleCond" | "StatusCond" | "ZeroReg" | "SIMDInfo" => {}
                other => panic!("Unexpected kind: {other}"),
            }
        }
        if needs_more {
            let _ = writeln!(out, "if !crate::inst::is_{}_valid(self) {{ return false; }}", snake(&opcode.name));
        }
        out.push_str("return true;\n");
        Gen::end_archs(out, began);
    });
    inst.push_str("false\n}\n");

    inst.push_str("pub fn admits_stack(&self, arg_index: usize) -> bool {\nlet args = &self.args;\nmatch self.kind.opcode {\n");
    for o in &opcodes {
        let _ = writeln!(inst, "Opcode::{} => {{", o.name);
        let num_args = if o.custom { 0 } else { o.overloads.iter().map(|ov| ov.signature.len()).max().unwrap_or(0) };
        if o.custom {
            let _ = writeln!(inst, "return {}Custom::admits_stack(self, arg_index);", o.name);
        } else if num_args > 0 {
            inst.push_str("match arg_index {\n");
            for arg_index in 0..num_args {
                let _ = writeln!(inst, "{arg_index} => {{");
                let (mut yes, mut no) = (0, 0);
                for ov in &o.overloads {
                    let use_addr = ov.signature.get(arg_index).map_or(false, |a| a.role == "UA");
                    for form in &ov.forms {
                        if form.kinds.get(arg_index).map_or(false, |k| k.name == "Addr") && !use_addr {
                            yes += 1;
                        } else {
                            no += 1;
                        }
                    }
                }
                if yes == 0 {
                    inst.push_str("return false;\n");
                } else if no == 0 {
                    inst.push_str("return true;\n");
                } else {
                    let need_switch = o.overloads.len() != 1;
                    if need_switch {
                        inst.push_str("match args.len() {\n");
                    }
                    for ov in &o.overloads {
                        let use_addr = ov.signature.get(arg_index).map_or(false, |a| a.role == "UA");
                        let (mut y, mut n) = (0, 0);
                        for form in &ov.forms {
                            if form.kinds.get(arg_index).map_or(false, |k| k.name == "Addr") && !use_addr {
                                y += 1;
                            } else {
                                n += 1;
                            }
                        }
                        if y == 0 {
                            continue;
                        }
                        if need_switch {
                            let _ = writeln!(inst, "{} => {{", ov.signature.len());
                        }
                        if n == 0 {
                            inst.push_str("return true;\n");
                        } else {
                            let forms: Vec<&Form> = ov.forms.iter().collect();
                            let getter = move |c: usize| {
                                if c == arg_index {
                                    "ArgKind::Addr".to_string()
                                } else {
                                    format!("args[{c}].kind()")
                                }
                            };
                            let filter = move |forms: &[&Form]| !forms.iter().any(|f| f.kinds[arg_index].name == "Addr");
                            match_forms(&mut inst, Speed::Safe, &forms, 0, &getter, &filter, &mut |out, form| {
                                let began = gen.begin_archs(out, &form.archs);
                                if began != Some(false) {
                                    out.push_str("return true;\n");
                                }
                                Gen::end_archs(out, began);
                            });
                        }
                        if need_switch {
                            inst.push_str("}\n");
                        }
                    }
                    if need_switch {
                        inst.push_str("_ => {}\n}\n");
                    }
                }
                inst.push_str("}\n");
            }
            inst.push_str("_ => {}\n}\n");
        }
        inst.push_str("}\n");
    }
    inst.push_str("}\nfalse\n}\n");

    inst.push_str("pub fn admits_extended_offset_addr(&self, arg_index: usize) -> bool {\nmatch self.kind.opcode {\n");
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::admits_extended_offset_addr(self, arg_index),", o.name);
    }
    inst.push_str("_ => false,\n}\n}\n");

    inst.push_str("pub fn is_terminal(&self) -> bool {\nmatch self.kind.opcode {\n");
    let terminals: Vec<String> = opcodes.iter().filter(|o| o.attributes.terminal).map(|o| format!("Opcode::{}", o.name)).collect();
    if !terminals.is_empty() {
        let _ = writeln!(inst, "{} => true,", terminals.join(" | "));
    }
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::is_terminal(self),", o.name);
    }
    inst.push_str("_ => false,\n}\n}\n");

    inst.push_str("pub fn needs_frame(&self) -> bool {\nmatch self.kind.opcode {\n");
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::needs_frame(self),", o.name);
    }
    inst.push_str("_ => false,\n}\n}\n");

    inst.push_str("pub fn has_non_arg_non_control_effects(&self) -> bool {\nif self.kind.effects { return true; }\nmatch self.kind.opcode {\n");
    let effects: Vec<String> = opcodes.iter().filter(|o| o.attributes.effects).map(|o| format!("Opcode::{}", o.name)).collect();
    if !effects.is_empty() {
        let _ = writeln!(inst, "{} => true,", effects.join(" | "));
    }
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::has_non_arg_non_control_effects(self),", o.name);
    }
    inst.push_str("_ => false,\n}\n}\n");

    inst.push_str("pub fn has_non_arg_effects(&self) -> bool {\nif self.kind.effects { return true; }\nmatch self.kind.opcode {\n");
    let effects: Vec<String> = opcodes
        .iter()
        .filter(|o| o.attributes.terminal || o.attributes.effects)
        .map(|o| format!("Opcode::{}", o.name))
        .collect();
    if !effects.is_empty() {
        let _ = writeln!(inst, "{} => true,", effects.join(" | "));
    }
    for o in opcodes.iter().filter(|o| o.custom) {
        let _ = writeln!(inst, "Opcode::{0} => {0}Custom::has_non_arg_effects(self),", o.name);
    }
    inst.push_str("_ => false,\n}\n}\n");

    let methods = method_signatures(&gen, &opcodes);
    inst.push_str("pub fn generate(&self, jit: &mut dyn MacroAssembler, context: &mut GenerationContext) -> Jump {\nlet args = &self.args;\nlet features = context.code().target_features();\n");
    match_inst_overload_form(&mut inst, Speed::Fast, &opcodes, &mut |out, opcode, overload, form| {
        if opcode.custom {
            let _ = writeln!(out, "return {}Custom::generate(self, jit, context);", opcode.name);
            return;
        }
        if opcode.attributes.nocode {
            out.push_str("return Jump::default();\n");
            return;
        }
        let overload = overload.unwrap();
        let form = form.unwrap();
        let began = gen.begin_archs(out, &form.archs);
        if began == Some(false) {
            return;
        }
        let base = escape_keyword(snake(form.alt_name.as_deref().unwrap_or(&opcode.masm_name())));
        let mut tags = Vec::new();
        let mut exprs = Vec::new();
        for (i, kind) in form.kinds.iter().enumerate() {
            let (tag, _, expr) = param_type(&kind.name, &overload.signature[i].bank);
            tags.push(tag);
            exprs.push(format!("args[{i}].{expr}"));
        }
        let name = method_name(&methods, &base, &tags);
        if opcode.attributes.branch {
            let _ = writeln!(out, "return jit.{name}({});", exprs.join(", "));
        } else {
            let _ = writeln!(out, "jit.{name}({});\nreturn Jump::default();", exprs.join(", "));
        }
        Gen::end_archs(out, began);
    });
    inst.push_str("panic!(\"no form to generate {:?}\", self.kind)\n}\n");
    inst.push_str("}\n");

    let mut masm = String::new();
    masm.push_str("pub trait MacroAssemblerOps {\n");
    let mut sorted: BTreeMap<String, String> = BTreeMap::new();
    for m in &methods {
        let name = method_name(&methods, &m.base, &m.tags);
        let params: Vec<String> = m.types.iter().enumerate().map(|(i, t)| format!("a{i}: {t}")).collect();
        let ret = if m.branch { " -> Jump" } else { "" };
        let mut params_all = vec!["&mut self".to_string()];
        params_all.extend(params);
        sorted.insert(name.clone(), format!("fn {name}({}){ret};", params_all.join(", ")));
    }
    for (_, sig) in sorted {
        masm.push_str(&sig);
        masm.push('\n');
    }
    masm.push_str("}\n");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("air_opcode.rs"), out).unwrap();
    std::fs::write(out_dir.join("air_opcode_generated.rs"), inst).unwrap();
    std::fs::write(out_dir.join("air_masm_ops.rs"), masm).unwrap();
}
