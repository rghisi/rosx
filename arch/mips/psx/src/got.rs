pub const DT_PLTGOT: i32 = 3;
pub const DT_MIPS_SYMTABNO: i32 = 0x7000_0012;
pub const DT_MIPS_LOCAL_GOTNO: i32 = 0x7000_000A;
pub const DT_MIPS_GOTSYM: i32 = 0x7000_0013;

const DYNAMIC_ENTRY: usize = 8;
const GOT_SLOT: usize = 4;

#[derive(Debug, PartialEq, Eq)]
pub enum GotError {
    Malformed,
    GlobalGot,
}

pub fn rebase(
    image: &mut [u8],
    base: usize,
    dynamic_offset: usize,
    dynamic_size: usize,
) -> Result<(), GotError> {
    let end = dynamic_offset
        .checked_add(dynamic_size)
        .ok_or(GotError::Malformed)?;
    if end > image.len() {
        return Err(GotError::Malformed);
    }

    let mut pltgot: Option<u32> = None;
    let mut local_gotno: Option<u32> = None;
    let mut gotsym: Option<u32> = None;
    let mut symtabno: Option<u32> = None;
    let mut offset = dynamic_offset;
    while offset + DYNAMIC_ENTRY <= end {
        let tag = read_u32(image, offset)? as i32;
        if tag == 0 {
            break;
        }
        let val = read_u32(image, offset + 4)?;
        match tag {
            DT_PLTGOT => pltgot = Some(val),
            DT_MIPS_LOCAL_GOTNO => local_gotno = Some(val),
            DT_MIPS_GOTSYM => gotsym = Some(val),
            DT_MIPS_SYMTABNO => symtabno = Some(val),
            _ => {}
        }
        offset += DYNAMIC_ENTRY;
    }

    if let (Some(symtabno), Some(gotsym)) = (symtabno, gotsym) {
        if symtabno > gotsym {
            return Err(GotError::GlobalGot);
        }
    }
    let local_gotno = local_gotno.ok_or(GotError::Malformed)?;
    let got_base = pltgot.ok_or(GotError::Malformed)? as usize;

    for slot in 0..local_gotno as usize {
        let at = got_base
            .checked_add(slot * GOT_SLOT)
            .ok_or(GotError::Malformed)?;
        let current = read_u32(image, at)?;
        write_u32(image, at, current.wrapping_add(base as u32))?;
    }
    Ok(())
}

fn read_u32(image: &[u8], at: usize) -> Result<u32, GotError> {
    let end = at.checked_add(GOT_SLOT).ok_or(GotError::Malformed)?;
    let Some(bytes) = image.get(at..end) else {
        return Err(GotError::Malformed);
    };
    let Ok(bytes) = <[u8; GOT_SLOT]>::try_from(bytes) else {
        return Err(GotError::Malformed);
    };
    Ok(u32::from_le_bytes(bytes))
}

fn write_u32(image: &mut [u8], at: usize, value: u32) -> Result<(), GotError> {
    let end = at.checked_add(GOT_SLOT).ok_or(GotError::Malformed)?;
    let Some(bytes) = image.get_mut(at..end) else {
        return Err(GotError::Malformed);
    };
    bytes.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DT_MIPS_GOTSYM, DT_MIPS_LOCAL_GOTNO, DT_MIPS_SYMTABNO, DT_PLTGOT, GotError, rebase};

    const BASE: usize = 0x1000;

    fn fixture(entries: &[(i32, u32)], got: &[u32]) -> (Vec<u8>, usize, usize, usize) {
        let dynamic_size = entries.len() * 8;
        let got_at = dynamic_size;
        let mut image = vec![0u8; got_at + got.len() * 4];
        for (i, (tag, val)) in entries.iter().enumerate() {
            image[i * 8..i * 8 + 4].copy_from_slice(&tag.to_le_bytes());
            let val = if *tag == DT_PLTGOT { got_at as u32 } else { *val };
            image[i * 8 + 4..i * 8 + 8].copy_from_slice(&val.to_le_bytes());
        }
        for (i, slot) in got.iter().enumerate() {
            image[got_at + i * 4..got_at + i * 4 + 4].copy_from_slice(&slot.to_le_bytes());
        }
        (image, 0, dynamic_size, got_at)
    }

    fn local_only(local_gotno: u32) -> Vec<(i32, u32)> {
        vec![
            (DT_PLTGOT, 16),
            (DT_MIPS_LOCAL_GOTNO, local_gotno),
            (0, 0),
        ]
    }

    fn slot(image: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(image[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn local_got_slots_take_the_load_base() {
        let (mut image, offset, size, got_at) =
            fixture(&local_only(2), &[0x8000_0000, 0x8001_0000, 0]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Ok(()));
        assert_eq!(slot(&image, got_at), 0x8000_1000);
        assert_eq!(slot(&image, got_at + 4), 0x8001_1000);
        assert_eq!(slot(&image, got_at + 8), 0, "the slot past LOCAL_GOTNO is untouched");
    }

    #[test]
    fn a_global_got_is_refused() {
        let mut entries = local_only(2);
        entries.insert(2, (DT_MIPS_GOTSYM, 2));
        entries.insert(2, (DT_MIPS_SYMTABNO, 3));
        let (mut image, offset, size, got_at) = fixture(&entries, &[0x8000_0000, 0x8001_0000]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Err(GotError::GlobalGot));
        assert_eq!(slot(&image, got_at), 0x8000_0000, "a refused image is left alone");
    }

    #[test]
    fn a_symtab_that_ends_at_gotsym_is_all_local_and_rebases() {
        let mut entries = local_only(2);
        entries.insert(2, (DT_MIPS_GOTSYM, 2));
        entries.insert(2, (DT_MIPS_SYMTABNO, 2));
        let (mut image, offset, size, got_at) = fixture(&entries, &[0x8000_0000, 0x8001_0000]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Ok(()));
        assert_eq!(slot(&image, got_at), 0x8000_1000);
    }

    #[test]
    fn a_missing_local_gotno_or_pltgot_is_malformed() {
        let (mut image, offset, size, _) = fixture(&[(DT_PLTGOT, 16), (0, 0)], &[0]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Err(GotError::Malformed));

        let (mut image, offset, size, _) = fixture(&[(DT_MIPS_LOCAL_GOTNO, 1), (0, 0)], &[0]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Err(GotError::Malformed));
    }

    #[test]
    fn a_got_slot_past_the_image_is_malformed() {
        let (mut image, offset, size, _) = fixture(&local_only(3), &[0x8000_0000, 0x8001_0000]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Err(GotError::Malformed));
    }

    #[test]
    fn a_dynamic_window_past_the_image_is_malformed() {
        let (mut image, offset, _, _) = fixture(&local_only(1), &[0]);
        let len = image.len();
        assert_eq!(rebase(&mut image, BASE, offset, len + 8), Err(GotError::Malformed));
        assert_eq!(rebase(&mut image, BASE, len, 8), Err(GotError::Malformed));
    }

    #[test]
    fn the_walk_stops_at_the_null_tag() {
        let entries = vec![
            (DT_PLTGOT, 16),
            (DT_MIPS_LOCAL_GOTNO, 1),
            (0, 0),
            (DT_MIPS_SYMTABNO, 9999),
            (DT_MIPS_GOTSYM, 1),
            (0x7fff_ffff, 1),
        ];
        let (mut image, offset, size, got_at) = fixture(&entries, &[0x8000_0000]);
        assert_eq!(rebase(&mut image, BASE, offset, size), Ok(()));
        assert_eq!(slot(&image, got_at), 0x8000_1000);
    }

    #[test]
    fn a_slot_near_the_top_wraps_instead_of_panicking() {
        let (mut image, offset, size, got_at) = fixture(&local_only(1), &[0xffff_ffff]);
        assert_eq!(rebase(&mut image, 2, offset, size), Ok(()));
        assert_eq!(slot(&image, got_at), 1);
    }
}
