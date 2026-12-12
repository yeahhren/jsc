// Ported from JavaScriptCore assembler/CodeLocation.h and MacroAssemblerCodeRef.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct CodePtr(pub usize);

impl CodePtr {
    pub fn from_ptr<T>(p: *const T) -> Self {
        CodePtr(p as usize)
    }

    pub fn executable_address(&self) -> *mut u8 {
        self.0 as *mut u8
    }

    pub fn data_location(&self) -> *mut u8 {
        self.0 as *mut u8
    }

    pub fn untagged_ptr(&self) -> usize {
        self.0
    }

    pub fn is_null(&self) -> bool {
        self.0 == 0
    }

    pub fn offset(&self, by: isize) -> CodePtr {
        CodePtr((self.0 as isize + by) as usize)
    }
}

macro_rules! code_location {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
        pub struct $name(pub CodePtr);

        impl $name {
            pub fn new(p: *const u8) -> Self {
                $name(CodePtr(p as usize))
            }

            pub fn data_location(&self) -> *mut u8 {
                self.0.data_location()
            }

            pub fn executable_address(&self) -> *mut u8 {
                self.0.executable_address()
            }

            pub fn code_ptr(&self) -> CodePtr {
                self.0
            }

            pub fn label_at_offset(&self, offset: isize) -> CodeLocationLabel {
                CodeLocationLabel(self.0.offset(offset))
            }

            pub fn jump_at_offset(&self, offset: isize) -> CodeLocationJump {
                CodeLocationJump(self.0.offset(offset))
            }

            pub fn call_at_offset(&self, offset: isize) -> CodeLocationCall {
                CodeLocationCall(self.0.offset(offset))
            }

            pub fn data_label_ptr_at_offset(&self, offset: isize) -> CodeLocationDataLabelPtr {
                CodeLocationDataLabelPtr(self.0.offset(offset))
            }

            pub fn data_label32_at_offset(&self, offset: isize) -> CodeLocationDataLabel32 {
                CodeLocationDataLabel32(self.0.offset(offset))
            }

            pub fn data_label_compact_at_offset(&self, offset: isize) -> CodeLocationDataLabelCompact {
                CodeLocationDataLabelCompact(self.0.offset(offset))
            }
        }
    };
}

code_location!(CodeLocationInstruction);
code_location!(CodeLocationLabel);
code_location!(CodeLocationJump);
code_location!(CodeLocationCall);
code_location!(CodeLocationNearCall);
code_location!(CodeLocationDataLabelPtr);
code_location!(CodeLocationDataLabel32);
code_location!(CodeLocationDataLabelCompact);
code_location!(CodeLocationConvertibleLoad);

impl From<CodePtr> for CodeLocationLabel {
    fn from(p: CodePtr) -> Self {
        CodeLocationLabel(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NearCallMode {
    Regular,
    Tail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroAssemblerCodeRef {
    pub code: CodePtr,
    pub size: usize,
}

impl MacroAssemblerCodeRef {
    pub fn code(&self) -> CodePtr {
        self.code
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn entrypoint(&self) -> CodeLocationLabel {
        CodeLocationLabel(self.code)
    }
}
