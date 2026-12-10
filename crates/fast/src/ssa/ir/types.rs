#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct SpecType(pub u32);

impl SpecType {
    pub const NONE: SpecType = SpecType(0);
    pub const INT32: SpecType = SpecType(1 << 0);
    pub const INT_AS_DOUBLE: SpecType = SpecType(1 << 1);
    pub const NON_INT_DOUBLE: SpecType = SpecType(1 << 2);
    pub const BOOL: SpecType = SpecType(1 << 3);
    pub const UNDEFINED: SpecType = SpecType(1 << 4);
    pub const NULL: SpecType = SpecType(1 << 5);
    pub const EMPTY: SpecType = SpecType(1 << 6);
    pub const STRING: SpecType = SpecType(1 << 7);
    pub const BIGINT: SpecType = SpecType(1 << 8);
    pub const SYMBOL: SpecType = SpecType(1 << 9);
    pub const OBJ_ORDINARY: SpecType = SpecType(1 << 10);
    pub const ARRAY: SpecType = SpecType(1 << 11);
    pub const FUNCTION: SpecType = SpecType(1 << 12);
    pub const TYPED_ARRAY: SpecType = SpecType(1 << 13);
    pub const OBJ_OTHER: SpecType = SpecType(1 << 14);
    pub const NUMBER: SpecType = SpecType(0b111);
    pub const INTEGRAL: SpecType = SpecType(0b011);
    pub const OTHER: SpecType = SpecType((1 << 4) | (1 << 5));
    pub const REFCOUNTED: SpecType = SpecType((1 << 7) | (1 << 8) | (1 << 9));
    pub const OBJECT: SpecType = SpecType((1 << 10) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 14));
    pub const TOP: SpecType = SpecType((1 << 15) - 1);

    pub fn union(self, o: SpecType) -> SpecType {
        SpecType(self.0 | o.0)
    }

    pub fn inter(self, o: SpecType) -> SpecType {
        SpecType(self.0 & o.0)
    }

    pub fn minus(self, o: SpecType) -> SpecType {
        SpecType(self.0 & !o.0)
    }

    pub fn within(self, o: SpecType) -> bool {
        self.0 & !o.0 == 0
    }

    pub fn overlaps(self, o: SpecType) -> bool {
        self.0 & o.0 != 0
    }

    pub fn is_none(self) -> bool {
        self.0 == 0
    }

    pub fn of_bits(bits: u64) -> SpecType {
        use overture_engine::value::*;
        if bits < NUM_LIMIT {
            let x = f64::from_bits(bits);
            if x.fract() == 0.0 && x.abs() < 2147483648.0 && !(x == 0.0 && x.is_sign_negative()) {
                SpecType::INT32
            } else if x.is_finite()
                && x.fract() == 0.0
                && x.abs() < 9007199254740992.0
                && !(x == 0.0 && x.is_sign_negative())
            {
                SpecType::INT_AS_DOUBLE
            } else {
                SpecType::NON_INT_DOUBLE
            }
        } else if bits == UNDEFINED_BITS {
            SpecType::UNDEFINED
        } else if bits == NULL_BITS {
            SpecType::NULL
        } else if bits == EMPTY_BITS {
            SpecType::EMPTY
        } else {
            match bits >> TAG_SHIFT {
                t if t == T_BOOL => SpecType::BOOL,
                t if t == T_STR => SpecType::STRING,
                t if t == T_BIG => SpecType::BIGINT,
                t if t == T_SYM => SpecType::SYMBOL,
                _ => SpecType::OBJECT,
            }
        }
    }

    pub fn name(self) -> String {
        if self == SpecType::TOP {
            return "Top".into();
        }
        if self.is_none() {
            return "None".into();
        }
        let names = [
            "I32", "IntD", "Dbl", "Bool", "Undef", "Null", "Empty", "Str", "Big", "Sym", "Obj", "Arr", "Fn", "TA",
            "ObjX",
        ];
        let mut v = Vec::new();
        for (i, n) in names.iter().enumerate() {
            if self.0 & (1 << i) != 0 {
                v.push(*n);
            }
        }
        v.join("|")
    }
}
