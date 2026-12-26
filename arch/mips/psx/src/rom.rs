const MAGIC: [u8; 8] = *b"ROSXROM1";
const HEADER_BYTES: usize = 12;
const ENTRY_TAIL: usize = 8;

pub fn exact_len(image: &[u8]) -> Option<usize> {
    if image.len() < HEADER_BYTES || image[..8] != MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(image[8..12].try_into().ok()?) as usize;
    let mut cursor = HEADER_BYTES;
    let mut exact: Option<usize> = None;
    for _ in 0..count {
        let name_len = *image.get(cursor)? as usize;
        let fields = cursor.checked_add(1)?.checked_add(name_len)?;
        let record_end = fields.checked_add(ENTRY_TAIL)?;
        if record_end > image.len() {
            return None;
        }
        let tail: [u8; ENTRY_TAIL] = image[fields..record_end].try_into().ok()?;
        let offset = u32::from_le_bytes(tail[..4].try_into().ok()?) as usize;
        let len = u32::from_le_bytes(tail[4..].try_into().ok()?) as usize;
        let end = offset.checked_add(len)?;
        if end > image.len() {
            return None;
        }
        exact = Some(exact.map_or(end, |seen| seen.max(end)));
        cursor = record_end;
    }
    Some(exact.unwrap_or(HEADER_BYTES))
}

#[cfg(test)]
mod tests {
    use super::{MAGIC, exact_len};

    fn entry(name: &str, offset: u32, len: u32) -> Vec<u8> {
        let mut record = vec![name.len() as u8];
        record.extend_from_slice(name.as_bytes());
        record.extend_from_slice(&offset.to_le_bytes());
        record.extend_from_slice(&len.to_le_bytes());
        record
    }

    fn image(count: u32, records: &[Vec<u8>]) -> Vec<u8> {
        let mut image = MAGIC.to_vec();
        image.extend_from_slice(&count.to_le_bytes());
        for record in records {
            image.extend_from_slice(record);
        }
        image
    }

    #[test]
    fn the_exact_length_is_the_last_declared_byte() {
        let mut image = image(
            3,
            &[entry("init", 12, 100), entry("init.cfg", 200, 50), entry("shell", 130, 60)],
        );
        image.resize(250, 0);
        assert_eq!(exact_len(&image), Some(250));
    }

    #[test]
    fn a_header_alone_is_twelve_bytes() {
        assert_eq!(exact_len(&image(0, &[])), Some(12));
    }

    #[test]
    fn trailing_bytes_past_the_last_entry_do_not_extend_it() {
        let mut image = image(1, &[entry("init", 12, 100)]);
        image.extend(vec![0u8; 4096]);
        assert_eq!(exact_len(&image), Some(112));
    }

    #[test]
    fn a_truncated_record_or_bad_magic_is_refused() {
        assert_eq!(exact_len(&image(1, &[entry("init", 12, 100)])[..20]), None);
        assert_eq!(exact_len(b"NOTAROM1\0\0\0\0"), None);
        assert_eq!(exact_len(b"ROS"), None);
    }

    #[test]
    fn an_entry_reaching_past_the_image_is_refused() {
        let image = image(1, &[entry("init", 12, 4096)]);
        assert_eq!(exact_len(&image), None);
    }

    #[test]
    fn the_encoder_output_measures_to_its_own_length() {
        for files in [
            vec![("init", b"elf bytes".as_slice()), ("init.cfg", b"plan")],
            vec![("only", b"x")],
        ] {
            let encoded = system::rom::encode(&files);
            assert_eq!(exact_len(&encoded), Some(encoded.len()));
            let parsed = system::rom::RomImage::parse(&encoded).unwrap();
            let declared = parsed
                .files()
                .map(|file| file.offset + file.len)
                .max()
                .unwrap_or(12);
            assert_eq!(exact_len(&encoded), Some(declared));
        }
    }
}
