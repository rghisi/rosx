pub const IPC_REGISTRY_VERSION: u8 = 1;
pub const IPC_PATH_BYTES: usize = 32;
pub const IPC_LINKS_PER_SERVICE: usize = 8;
pub const IPC_OWNER_KERNEL: u32 = 0;
pub const IPC_SERVICE_STATE_BOUND: u8 = 0;
pub const IPC_SERVICE_STATE_KERNEL: u8 = 1;

pub const IPC_LIST_HEADER_BYTES: usize = 5;
pub const IPC_CLASS_ENTRY_BYTES: usize = IPC_PATH_BYTES;
pub const IPC_SERVICE_ENTRY_BYTES: usize =
    IPC_PATH_BYTES + 4 + 1 + 1 + 1 + IPC_LINKS_PER_SERVICE * IPC_PATH_BYTES;

const ENTRY_OWNER_OFFSET: usize = IPC_PATH_BYTES;
const ENTRY_STATE_OFFSET: usize = ENTRY_OWNER_OFFSET + 4;
const ENTRY_LINK_COUNT_OFFSET: usize = ENTRY_STATE_OFFSET + 1;
const ENTRY_LINK_OVERFLOW_OFFSET: usize = ENTRY_LINK_COUNT_OFFSET + 1;
const ENTRY_LINKS_OFFSET: usize = ENTRY_LINK_OVERFLOW_OFFSET + 1;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IpcServiceRecord<'a> {
    pub path: &'a str,
    pub owner: u32,
    pub state: u8,
    pub links: &'a [&'a str],
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IpcServiceEntry<'a> {
    pub path: &'a str,
    pub owner: u32,
    pub state: u8,
    pub link_count: u8,
    pub links_overflow: bool,
    pub links: [&'a str; IPC_LINKS_PER_SERVICE],
}

pub fn class_list_bytes_for(entry_count: usize) -> usize {
    IPC_LIST_HEADER_BYTES + entry_count * IPC_CLASS_ENTRY_BYTES
}

pub fn service_list_bytes_for(entry_count: usize) -> usize {
    IPC_LIST_HEADER_BYTES + entry_count * IPC_SERVICE_ENTRY_BYTES
}

pub fn encode_class_list(classes: &[&str], out: &mut [u8]) -> Option<usize> {
    let needed = class_list_bytes_for(classes.len());
    if out.len() < IPC_LIST_HEADER_BYTES {
        return Some(needed);
    }
    out[0] = IPC_REGISTRY_VERSION;
    out[1..5].copy_from_slice(&(classes.len() as u32).to_le_bytes());
    let writable = (out.len() - IPC_LIST_HEADER_BYTES) / IPC_CLASS_ENTRY_BYTES;
    for (index, class) in classes.iter().take(writable).enumerate() {
        let base = IPC_LIST_HEADER_BYTES + index * IPC_CLASS_ENTRY_BYTES;
        write_path(&mut out[base..base + IPC_CLASS_ENTRY_BYTES], class)?;
    }
    Some(needed)
}

pub fn encode_service_list(services: &[IpcServiceRecord<'_>], out: &mut [u8]) -> Option<usize> {
    let needed = service_list_bytes_for(services.len());
    if out.len() < IPC_LIST_HEADER_BYTES {
        return Some(needed);
    }
    out[0] = IPC_REGISTRY_VERSION;
    out[1..5].copy_from_slice(&(services.len() as u32).to_le_bytes());
    let writable = (out.len() - IPC_LIST_HEADER_BYTES) / IPC_SERVICE_ENTRY_BYTES;
    for (index, service) in services.iter().take(writable).enumerate() {
        let base = IPC_LIST_HEADER_BYTES + index * IPC_SERVICE_ENTRY_BYTES;
        let row = &mut out[base..base + IPC_SERVICE_ENTRY_BYTES];
        row.fill(0);
        write_path(&mut row[..IPC_PATH_BYTES], service.path)?;
        row[ENTRY_OWNER_OFFSET..ENTRY_OWNER_OFFSET + 4].copy_from_slice(&service.owner.to_le_bytes());
        row[ENTRY_STATE_OFFSET] = service.state;
        let links = service.links.len().min(IPC_LINKS_PER_SERVICE);
        row[ENTRY_LINK_COUNT_OFFSET] = links as u8;
        row[ENTRY_LINK_OVERFLOW_OFFSET] = u8::from(service.links.len() > IPC_LINKS_PER_SERVICE);
        for (slot, link) in service.links.iter().take(IPC_LINKS_PER_SERVICE).enumerate() {
            let start = ENTRY_LINKS_OFFSET + slot * IPC_PATH_BYTES;
            write_path(&mut row[start..start + IPC_PATH_BYTES], link)?;
        }
    }
    Some(needed)
}

pub fn decode_list_header(blob: &[u8]) -> Option<usize> {
    if blob.len() < IPC_LIST_HEADER_BYTES || blob[0] != IPC_REGISTRY_VERSION {
        return None;
    }
    Some(u32::from_le_bytes(blob[1..5].try_into().unwrap()) as usize)
}

pub fn decode_class(blob: &[u8], index: usize) -> Option<&str> {
    let count = decode_list_header(blob)?;
    if index >= count {
        return None;
    }
    let base = IPC_LIST_HEADER_BYTES + index * IPC_CLASS_ENTRY_BYTES;
    read_path(blob.get(base..base + IPC_CLASS_ENTRY_BYTES)?)
}

pub fn decode_service_entry(blob: &[u8], index: usize) -> Option<IpcServiceEntry<'_>> {
    let count = decode_list_header(blob)?;
    if index >= count {
        return None;
    }
    let base = IPC_LIST_HEADER_BYTES + index * IPC_SERVICE_ENTRY_BYTES;
    let row = blob.get(base..base + IPC_SERVICE_ENTRY_BYTES)?;
    let mut links: [&str; IPC_LINKS_PER_SERVICE] = [""; IPC_LINKS_PER_SERVICE];
    let link_count = row[ENTRY_LINK_COUNT_OFFSET].min(IPC_LINKS_PER_SERVICE as u8);
    for (slot, field) in links.iter_mut().take(link_count as usize).enumerate() {
        let start = ENTRY_LINKS_OFFSET + slot * IPC_PATH_BYTES;
        *field = read_path(&row[start..start + IPC_PATH_BYTES])?;
    }
    Some(IpcServiceEntry {
        path: read_path(&row[..IPC_PATH_BYTES])?,
        owner: u32::from_le_bytes(row[ENTRY_OWNER_OFFSET..ENTRY_OWNER_OFFSET + 4].try_into().unwrap()),
        state: row[ENTRY_STATE_OFFSET],
        link_count,
        links_overflow: row[ENTRY_LINK_OVERFLOW_OFFSET] != 0,
        links,
    })
}

fn write_path(field: &mut [u8], path: &str) -> Option<()> {
    if path.len() > field.len() {
        return None;
    }
    field.fill(0);
    field[..path.len()].copy_from_slice(path.as_bytes());
    Some(())
}

fn read_path(field: &[u8]) -> Option<&str> {
    let len = field.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
    core::str::from_utf8(&field[..len]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    fn sample_services() -> Vec<IpcServiceRecord<'static>> {
        vec![
            IpcServiceRecord {
                path: "ethernet/ne2k0",
                owner: 7,
                state: IPC_SERVICE_STATE_BOUND,
                links: &["ip/ip0"],
            },
            IpcServiceRecord {
                path: "kstats/kstatsd0",
                owner: IPC_OWNER_KERNEL,
                state: IPC_SERVICE_STATE_KERNEL,
                links: &[],
            },
        ]
    }

    #[test]
    fn the_class_list_roundtrips_through_the_buffer() {
        let classes = ["alpha", "beta", "gamma"];
        let mut blob = vec![0u8; class_list_bytes_for(classes.len())];
        assert_eq!(encode_class_list(&classes, &mut blob), Some(blob.len()));
        assert_eq!(decode_list_header(&blob), Some(3));
        assert_eq!(decode_class(&blob, 0), Some("alpha"));
        assert_eq!(decode_class(&blob, 1), Some("beta"));
        assert_eq!(decode_class(&blob, 2), Some("gamma"));
        assert_eq!(decode_class(&blob, 3), None);
    }

    #[test]
    fn the_service_list_roundtrips_through_the_buffer() {
        let services = sample_services();
        let mut blob = vec![0u8; service_list_bytes_for(services.len())];
        assert_eq!(encode_service_list(&services, &mut blob), Some(blob.len()));
        assert_eq!(decode_list_header(&blob), Some(2));
        let first = decode_service_entry(&blob, 0).unwrap();
        assert_eq!(first.path, "ethernet/ne2k0");
        assert_eq!(first.owner, 7);
        assert_eq!(first.state, IPC_SERVICE_STATE_BOUND);
        assert_eq!(first.link_count, 1);
        assert!(!first.links_overflow);
        assert_eq!(&first.links[..first.link_count as usize], &["ip/ip0"][..]);
        let second = decode_service_entry(&blob, 1).unwrap();
        assert_eq!(second.path, "kstats/kstatsd0");
        assert_eq!(second.owner, IPC_OWNER_KERNEL);
        assert_eq!(second.state, IPC_SERVICE_STATE_KERNEL);
        assert_eq!(second.link_count, 0);
        assert_eq!(decode_service_entry(&blob, 2), None);
    }

    #[test]
    fn a_full_length_path_roundtrips_without_a_terminator() {
        let full = "abcdefghijklmnopqrstuvwxyz012345";
        assert_eq!(full.len(), IPC_PATH_BYTES);
        let services = [IpcServiceRecord {
            path: full,
            owner: 1,
            state: IPC_SERVICE_STATE_BOUND,
            links: &[],
        }];
        let mut blob = vec![0u8; service_list_bytes_for(1)];
        assert_eq!(encode_service_list(&services, &mut blob), Some(blob.len()));
        assert_eq!(decode_service_entry(&blob, 0).unwrap().path, full);
    }

    #[test]
    fn the_link_array_caps_at_eight_and_flags_the_overflow() {
        let links: Vec<&str> = (0..10).map(|index| match index {
            0 => "lnk/zero",
            1 => "lnk/one",
            2 => "lnk/two",
            3 => "lnk/three",
            4 => "lnk/four",
            5 => "lnk/five",
            6 => "lnk/six",
            7 => "lnk/seven",
            8 => "lnk/eight",
            _ => "lnk/nine",
        }).collect();
        let services = [IpcServiceRecord {
            path: "lnk/owner",
            owner: 3,
            state: IPC_SERVICE_STATE_BOUND,
            links: &links,
        }];
        let mut blob = vec![0u8; service_list_bytes_for(1)];
        assert_eq!(encode_service_list(&services, &mut blob), Some(blob.len()));
        let entry = decode_service_entry(&blob, 0).unwrap();
        assert_eq!(entry.link_count, 8);
        assert!(entry.links_overflow);
        assert_eq!(&entry.links[..8], &["lnk/zero", "lnk/one", "lnk/two", "lnk/three", "lnk/four", "lnk/five", "lnk/six", "lnk/seven"]);
    }

    #[test]
    fn a_short_buffer_returns_the_needed_size_and_writes_whole_entries() {
        let services = sample_services();
        let needed = service_list_bytes_for(2);
        let mut blob = vec![0u8; IPC_LIST_HEADER_BYTES + IPC_SERVICE_ENTRY_BYTES + 10];
        assert_eq!(encode_service_list(&services, &mut blob), Some(needed));
        assert!(needed > blob.len());
        assert_eq!(decode_service_entry(&blob, 0).unwrap().path, "ethernet/ne2k0");
        assert_eq!(decode_service_entry(&blob, 1), None);
        assert!(blob[IPC_LIST_HEADER_BYTES + IPC_SERVICE_ENTRY_BYTES..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_buffer_too_small_for_the_header_writes_nothing() {
        let services = sample_services();
        let mut blob = [0u8; 4];
        assert_eq!(
            encode_service_list(&services, &mut blob),
            Some(service_list_bytes_for(2))
        );
        assert_eq!(blob, [0u8; 4]);
        assert_eq!(decode_list_header(&blob), None);
    }

    #[test]
    fn an_empty_list_encodes_to_the_header_alone() {
        let mut blob = vec![0u8; class_list_bytes_for(0)];
        assert_eq!(encode_class_list(&[], &mut blob), Some(IPC_LIST_HEADER_BYTES));
        assert_eq!(decode_list_header(&blob), Some(0));
        assert_eq!(decode_class(&blob, 0), None);
        let mut blob = vec![0u8; service_list_bytes_for(0)];
        assert_eq!(encode_service_list(&[], &mut blob), Some(IPC_LIST_HEADER_BYTES));
        assert_eq!(decode_list_header(&blob), Some(0));
        assert_eq!(decode_service_entry(&blob, 0), None);
    }

    #[test]
    fn a_foreign_version_is_refused() {
        let classes = ["alpha"];
        let mut blob = vec![0u8; class_list_bytes_for(1)];
        encode_class_list(&classes, &mut blob).unwrap();
        blob[0] = IPC_REGISTRY_VERSION + 1;
        assert_eq!(decode_list_header(&blob), None);
        assert_eq!(decode_class(&blob, 0), None);
    }

    #[test]
    fn short_paths_are_nul_padded_in_their_fields() {
        let classes = ["irq"];
        let mut blob = vec![0u8; class_list_bytes_for(1)];
        encode_class_list(&classes, &mut blob).unwrap();
        let field = &blob[IPC_LIST_HEADER_BYTES..];
        assert_eq!(&field[..3], b"irq");
        assert!(field[3..].iter().all(|byte| *byte == 0));
    }
}
