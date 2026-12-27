pub const OP_LL: u32 = 0x30;
pub const OP_SC: u32 = 0x38;

#[derive(Debug, PartialEq, Eq)]
pub enum LlSc {
    LoadLinked { rt: u8, rs: u8, offset: i32 },
    StoreConditional { rt: u8, rs: u8, offset: i32 },
    Neither,
}

pub fn classify(word: u32) -> LlSc {
    let fields = {
        let rt = ((word >> 16) & 0x1f) as u8;
        let rs = ((word >> 21) & 0x1f) as u8;
        let offset = (word & 0xffff) as u16 as i16 as i32;
        (rt, rs, offset)
    };
    match word >> 26 {
        OP_LL => LlSc::LoadLinked {
            rt: fields.0,
            rs: fields.1,
            offset: fields.2,
        },
        OP_SC => LlSc::StoreConditional {
            rt: fields.0,
            rs: fields.1,
            offset: fields.2,
        },
        _ => LlSc::Neither,
    }
}

#[cfg(test)]
mod tests {
    use super::{LlSc, classify};

    #[test]
    fn the_ll_encodings_llvm_emits_decode_to_load_linked() {
        assert_eq!(
            classify(0xc2a1_0000),
            LlSc::LoadLinked { rt: 1, rs: 21, offset: 0 }
        );
    }

    #[test]
    fn the_sc_encodings_llvm_emits_decode_to_store_conditional() {
        assert_eq!(
            classify(0xe2a2_0000),
            LlSc::StoreConditional { rt: 2, rs: 21, offset: 0 }
        );
    }

    #[test]
    fn the_offset_sign_extends() {
        assert_eq!(
            classify(0xc2a1_fffc),
            LlSc::LoadLinked { rt: 1, rs: 21, offset: -4 }
        );
        assert_eq!(
            classify(0xe2a2_0004),
            LlSc::StoreConditional { rt: 2, rs: 21, offset: 4 }
        );
    }

    #[test]
    fn the_spikes_hand_written_encodings_are_not_what_user_code_executes() {
        assert_eq!(classify(0xc488_0000), LlSc::Neither);
        assert_eq!(classify(0xe488_0000), LlSc::Neither);
    }

    #[test]
    fn the_other_cop_z_opcodes_that_trap_the_same_way_are_neither() {
        assert_eq!(classify(0x3c00_0000), LlSc::Neither);
        assert_eq!(classify(0x0000_0000), LlSc::Neither);
        assert_eq!(classify(0x2410_0005), LlSc::Neither);
    }
}
