const FDT_MAGIC: u32 = 0xd00d_feed;
const HEADER_BYTES: usize = 40;
const RESERVE_ENTRY_BYTES: usize = 16;
const MAX_DEPTH: usize = 16;
pub const MAX_RESERVED_REGIONS: usize = 16;
pub const MAX_SOC_DEVICES: usize = 16;
const TOKEN_BEGIN_NODE: u32 = 1;
const TOKEN_END_NODE: u32 = 2;
const TOKEN_PROP: u32 = 3;
const TOKEN_NOP: u32 = 4;
const TOKEN_END: u32 = 9;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum FdtError {
    TooSmall,
    BadMagic,
    BadVersion,
    BadHeader,
    BadReserveMap,
    Truncated,
    BadString,
    BadToken,
    UnbalancedTree,
    BadProperty,
    MissingTimebase,
    TooManyReserved,
    TooManySocDevices,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct MemoryRegion {
    pub start: u64,
    pub size: u64,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct SocDevice<'a> {
    pub name: &'a str,
    pub compatible: &'a str,
    pub address: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTree<'a> {
    memory: Option<MemoryRegion>,
    reserved: [MemoryRegion; MAX_RESERVED_REGIONS],
    reserved_count: usize,
    initrd: Option<MemoryRegion>,
    timebase_frequency: u64,
    soc: [SocDevice<'a>; MAX_SOC_DEVICES],
    soc_count: usize,
}

impl DeviceTree<'_> {
    pub fn memory(&self) -> Option<MemoryRegion> {
        self.memory
    }

    pub fn reserved(&self) -> &[MemoryRegion] {
        &self.reserved[..self.reserved_count]
    }

    pub fn initrd(&self) -> Option<MemoryRegion> {
        self.initrd
    }

    pub fn timebase_frequency(&self) -> u64 {
        self.timebase_frequency
    }

    pub fn soc_devices(&self) -> &[SocDevice<'_>] {
        &self.soc[..self.soc_count]
    }
}

pub fn declared_totalsize(blob: &[u8]) -> Option<u32> {
    if blob.len() < 8 {
        return None;
    }
    Some(u32::from_be_bytes([blob[4], blob[5], blob[6], blob[7]]))
}

pub fn parse(blob: &[u8]) -> Result<DeviceTree<'_>, FdtError> {
    let header = Header::read(blob)?;
    let mut walker = Walker {
        blob,
        strings_offset: header.strings_offset as usize,
        strings_size: header.strings_size as usize,
        pos: header.struct_offset as usize,
        end: header.struct_offset as usize + header.struct_size as usize,
        depth: 0,
        names: [None; MAX_DEPTH],
        cells: [(None, None); MAX_DEPTH],
        memory: None,
        reserved: [MemoryRegion { start: 0, size: 0 }; MAX_RESERVED_REGIONS],
        reserved_count: 0,
        initrd_start: None,
        initrd_end: None,
        timebase: None,
        soc: [
            SocDevice {
                name: "",
                compatible: "",
                address: 0,
                size: 0,
            };
            MAX_SOC_DEVICES
        ],
        soc_count: 0,
        soc_pending: None,
    };
    read_reserve_map(blob, &header, &mut walker)?;
    walker.run()?;

    let initrd = match (walker.initrd_start, walker.initrd_end) {
        (Some(start), Some(end)) if end >= start => Some(MemoryRegion { start, size: end - start }),
        _ => None,
    };
    Ok(DeviceTree {
        memory: walker.memory,
        reserved: walker.reserved,
        reserved_count: walker.reserved_count,
        initrd,
        timebase_frequency: walker.timebase.ok_or(FdtError::MissingTimebase)?,
        soc: walker.soc,
        soc_count: walker.soc_count,
    })
}

fn push_reserved(walker: &mut Walker<'_>, region: MemoryRegion) -> Result<(), FdtError> {
    if walker.reserved_count == MAX_RESERVED_REGIONS {
        return Err(FdtError::TooManyReserved);
    }
    walker.reserved[walker.reserved_count] = region;
    walker.reserved_count += 1;
    Ok(())
}

struct Header {
    totalsize: u32,
    struct_offset: u32,
    struct_size: u32,
    strings_offset: u32,
    strings_size: u32,
    reserve_offset: u32,
}

impl Header {
    fn read(blob: &[u8]) -> Result<Header, FdtError> {
        if blob.len() < HEADER_BYTES {
            return Err(FdtError::TooSmall);
        }
        let cell = |index: usize| {
            u32::from_be_bytes([blob[index * 4], blob[index * 4 + 1], blob[index * 4 + 2], blob[index * 4 + 3]])
        };
        if cell(0) != FDT_MAGIC {
            return Err(FdtError::BadMagic);
        }
        if !matches!(cell(5), 16 | 17) {
            return Err(FdtError::BadVersion);
        }
        let header = Header {
            totalsize: cell(1),
            struct_offset: cell(2),
            strings_offset: cell(3),
            reserve_offset: cell(4),
            strings_size: cell(8),
            struct_size: cell(9),
        };
        if header.totalsize < HEADER_BYTES as u32 || header.totalsize as usize > blob.len() {
            return Err(FdtError::BadHeader);
        }
        let struct_end = header.struct_offset.checked_add(header.struct_size);
        let strings_end = header.strings_offset.checked_add(header.strings_size);
        if struct_end.is_none_or(|end| end > blob.len() as u32)
            || strings_end.is_none_or(|end| end > blob.len() as u32)
            || header.struct_offset < HEADER_BYTES as u32
            || header.strings_offset < HEADER_BYTES as u32
            || header.reserve_offset < HEADER_BYTES as u32
            || header.reserve_offset > header.struct_offset
        {
            return Err(FdtError::BadHeader);
        }
        Ok(header)
    }
}

fn read_reserve_map(blob: &[u8], header: &Header, walker: &mut Walker<'_>) -> Result<(), FdtError> {
    let mut pos = header.reserve_offset as usize;
    let limit = header.struct_offset as usize;
    loop {
        if pos == limit {
            return Err(FdtError::BadReserveMap);
        }
        if pos + RESERVE_ENTRY_BYTES > limit {
            return Err(FdtError::BadReserveMap);
        }
        let address = u64::from_be_bytes(blob[pos..pos + 8].try_into().unwrap());
        let size = u64::from_be_bytes(blob[pos + 8..pos + 16].try_into().unwrap());
        pos += RESERVE_ENTRY_BYTES;
        if address == 0 && size == 0 {
            return Ok(());
        }
        push_reserved(walker, MemoryRegion { start: address, size })?;
    }
}

struct Walker<'a> {
    blob: &'a [u8],
    strings_offset: usize,
    strings_size: usize,
    pos: usize,
    end: usize,
    depth: usize,
    names: [Option<&'a [u8]>; MAX_DEPTH],
    cells: [(Option<u32>, Option<u32>); MAX_DEPTH],
    memory: Option<MemoryRegion>,
    reserved: [MemoryRegion; MAX_RESERVED_REGIONS],
    reserved_count: usize,
    initrd_start: Option<u64>,
    initrd_end: Option<u64>,
    timebase: Option<u64>,
    soc: [SocDevice<'a>; MAX_SOC_DEVICES],
    soc_count: usize,
    soc_pending: Option<(u64, u64)>,
}

impl<'a> Walker<'a> {
    fn run(&mut self) -> Result<(), FdtError> {
        while self.pos < self.end {
            let token = self.read_u32()?;
            match token {
                TOKEN_BEGIN_NODE => self.begin_node()?,
                TOKEN_END_NODE => self.end_node()?,
                TOKEN_PROP => self.property()?,
                TOKEN_NOP => {}
                TOKEN_END => return Ok(()),
                _ => return Err(FdtError::BadToken),
            }
        }
        Err(FdtError::Truncated)
    }

    fn read_u32(&mut self) -> Result<u32, FdtError> {
        let bytes = self.slice(self.pos, 4)?;
        self.pos += 4;
        Ok(u32::from_be_bytes(bytes.try_into().unwrap()))
    }

    fn slice(&self, from: usize, count: usize) -> Result<&'a [u8], FdtError> {
        let to = from.checked_add(count).ok_or(FdtError::Truncated)?;
        if to > self.blob.len() {
            return Err(FdtError::Truncated);
        }
        Ok(&self.blob[from..to])
    }

    fn align(&mut self) {
        self.pos = (self.pos + 3) & !3;
        if self.pos > self.end {
            self.pos = self.end;
        }
    }

    fn begin_node(&mut self) -> Result<(), FdtError> {
        let start = self.pos;
        while self.pos < self.blob.len() && self.blob[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.blob.len() || self.blob[self.pos] != 0 {
            return Err(FdtError::Truncated);
        }
        let name = &self.blob[start..self.pos];
        self.pos += 1;
        self.align();
        if self.depth >= MAX_DEPTH {
            return Err(FdtError::UnbalancedTree);
        }
        self.names[self.depth] = Some(name);
        self.depth += 1;
        Ok(())
    }

    fn end_node(&mut self) -> Result<(), FdtError> {
        self.align();
        if self.depth == 0 {
            return Err(FdtError::UnbalancedTree);
        }
        self.depth -= 1;
        self.names[self.depth] = None;
        Ok(())
    }

    fn node(&self) -> &'a [u8] {
        self.names[self.depth - 1].unwrap_or(b"")
    }

    fn parent(&self) -> &'a [u8] {
        if self.depth >= 2 {
            self.names[self.depth - 2].unwrap_or(b"")
        } else {
            b""
        }
    }

    fn property(&mut self) -> Result<(), FdtError> {
        let length = self.read_u32()? as usize;
        let name_offset = self.read_u32()? as usize;
        let value = self.slice(self.pos, length)?;
        self.pos += length;
        self.align();
        let name = self.property_name(name_offset)?;
        self.dispatch(name, value)
    }

    fn property_name(&self, name_offset: usize) -> Result<&'a str, FdtError> {
        if name_offset >= self.strings_size {
            return Err(FdtError::BadString);
        }
        let start = self.strings_offset + name_offset;
        let mut end = start;
        while end < self.blob.len() && self.blob[end] != 0 {
            end += 1;
        }
        if end >= self.blob.len() {
            return Err(FdtError::BadString);
        }
        core::str::from_utf8(&self.blob[start..end]).map_err(|_| FdtError::BadString)
    }

    fn dispatch(&mut self, name: &str, value: &'a [u8]) -> Result<(), FdtError> {
        let node = self.node();
        let parent = self.parent();
        match name {
            "#address-cells" => {
                self.cells[self.depth - 1].0 = Some(self.cell_u32(value)?);
            }
            "#size-cells" => {
                self.cells[self.depth - 1].1 = Some(self.cell_u32(value)?);
            }
            "" if self.depth == 1 && value.len() == RESERVE_ENTRY_BYTES => {
                let start = u64::from_be_bytes(value[..8].try_into().unwrap());
                let size = u64::from_be_bytes(value[8..].try_into().unwrap());
                push_reserved(self, MemoryRegion { start, size })?;
            }
            "timebase-frequency" if self.depth == 1 || node == b"cpus" => {
                self.timebase = Some(u64::from(self.cell_u32(value)?));
            }
            "reg" => self.reg(node, parent, value)?,
            "compatible" if parent == b"soc" => self.soc_compatible(value)?,
            "linux,initrd-start" | "initrd-start" => self.initrd_start = Some(self.initrd_cell(value)?),
            "linux,initrd-end" | "initrd-end" => self.initrd_end = Some(self.initrd_cell(value)?),
            _ => {}
        }
        Ok(())
    }

    fn cell_u32(&self, value: &[u8]) -> Result<u32, FdtError> {
        if value.len() < 4 {
            return Err(FdtError::BadProperty);
        }
        Ok(u32::from_be_bytes([value[0], value[1], value[2], value[3]]))
    }

    fn initrd_cell(&self, value: &[u8]) -> Result<u64, FdtError> {
        match value.len() {
            8 => Ok(u64::from_be_bytes(value.try_into().unwrap())),
            4 => Ok(u64::from(self.cell_u32(value)?)),
            _ => Err(FdtError::BadProperty),
        }
    }

    fn cells_for_children_of(&self, parent_index: usize) -> (u32, u32) {
        let mut address = None;
        let mut size = None;
        for index in (0..parent_index).rev() {
            if address.is_none() {
                address = self.cells[index].0;
            }
            if size.is_none() {
                size = self.cells[index].1;
            }
            if address.is_some() && size.is_some() {
                break;
            }
        }
        (address.unwrap_or(2), size.unwrap_or(2))
    }

    fn reg(&mut self, node: &'a [u8], parent: &'a [u8], value: &[u8]) -> Result<(), FdtError> {
        let (address_cells, size_cells) = self.cells_for_children_of(self.depth - 1);
        let needed = (address_cells + size_cells) as usize * 4;
        if value.len() < needed {
            return Err(FdtError::BadProperty);
        }
        let mut address = 0u64;
        for index in 0..address_cells as usize {
            address = (address << 32) | u64::from(self.cell_u32(&value[index * 4..])?);
        }
        let mut size = 0u64;
        for index in 0..size_cells as usize {
            size = (size << 32) | u64::from(self.cell_u32(&value[(address_cells as usize + index) * 4..])?);
        }
        if self.depth == 2 && node.starts_with(b"memory") && parent.is_empty() {
            self.memory = Some(MemoryRegion { start: address, size });
        } else if self.depth == 2 && node == b"reserved-memory" {
            push_reserved(self, MemoryRegion { start: address, size })?;
        } else if self.depth == 3 && parent == b"reserved-memory" {
            push_reserved(self, MemoryRegion { start: address, size })?;
        } else if self.depth == 3 && parent == b"soc" {
            self.soc_pending = Some((address, size));
        }
        Ok(())
    }

    fn soc_compatible(&mut self, value: &'a [u8]) -> Result<(), FdtError> {
        let mut end = 0;
        while end < value.len() && value[end] != 0 {
            end += 1;
        }
        if end == 0 {
            return Err(FdtError::BadProperty);
        }
        let compatible = core::str::from_utf8(&value[..end]).map_err(|_| FdtError::BadString)?;
        let name = core::str::from_utf8(self.node()).map_err(|_| FdtError::BadString)?;
        let (address, size) = self.soc_pending.take().unwrap_or((0, 0));
        if self.soc_count == MAX_SOC_DEVICES {
            return Err(FdtError::TooManySocDevices);
        }
        self.soc[self.soc_count] = SocDevice { name, compatible, address, size };
        self.soc_count += 1;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const VIRT: &[u8] = include_bytes!("../tests/fixtures/virt-128M.dtb");
    const VIRT_INITRD: &[u8] = include_bytes!("../tests/fixtures/virt-128M-initrd.dtb");

    fn region(start: u64, size: u64) -> MemoryRegion {
        MemoryRegion { start, size }
    }

    fn put_u32(blob: &mut Vec<u8>, value: u32) {
        blob.extend_from_slice(&value.to_be_bytes());
    }

    fn synth(with_timebase: bool) -> Vec<u8> {
        let strings: &[u8] = b"timebase-frequency\0";
        let mut blob = Vec::new();
        put_u32(&mut blob, FDT_MAGIC);
        put_u32(&mut blob, 0);
        put_u32(&mut blob, 56);
        put_u32(&mut blob, 0);
        put_u32(&mut blob, 40);
        put_u32(&mut blob, 17);
        put_u32(&mut blob, 16);
        put_u32(&mut blob, 0);
        put_u32(&mut blob, strings.len() as u32);
        put_u32(&mut blob, 0);
        blob.extend_from_slice(&[0u8; 16]);
        let struct_start = blob.len();
        put_u32(&mut blob, TOKEN_BEGIN_NODE);
        blob.push(0);
        blob.push(0);
        blob.push(0);
        blob.push(0);
        if with_timebase {
            put_u32(&mut blob, TOKEN_PROP);
            put_u32(&mut blob, 4);
            put_u32(&mut blob, 0);
            put_u32(&mut blob, 10_000_000);
        }
        put_u32(&mut blob, TOKEN_END_NODE);
        put_u32(&mut blob, TOKEN_END);
        let struct_size = blob.len() - struct_start;
        let strings_offset = blob.len();
        blob.extend_from_slice(strings);
        let totalsize = blob.len();
        blob[4..8].copy_from_slice(&(totalsize as u32).to_be_bytes());
        blob[36..40].copy_from_slice(&(struct_size as u32).to_be_bytes());
        blob[12..16].copy_from_slice(&(strings_offset as u32).to_be_bytes());
        blob
    }

    #[test]
    fn the_virt_fixture_parses_its_memory_clock_and_soc() {
        let tree = parse(VIRT).expect("the committed fixture parses");
        assert_eq!(tree.memory(), Some(region(0x8000_0000, 0x800_0000)));
        assert_eq!(tree.timebase_frequency(), 10_000_000);
        assert_eq!(tree.initrd(), None);
        let devices = tree.soc_devices();
        let serial = devices
            .iter()
            .find(|device| device.name == "serial@10000000")
            .expect("the fixture carries the UART");
        assert_eq!(serial.compatible, "ns16550a");
        assert_eq!(serial.address, 0x1000_0000);
        assert_eq!(serial.size, 0x100);
        let plic = devices
            .iter()
            .find(|device| device.name == "plic@c000000")
            .expect("the fixture carries the PLIC");
        assert_eq!(plic.compatible, "sifive,plic-1.0.0");
        assert_eq!(plic.address, 0x0c00_0000);
    }

    #[test]
    fn the_initrd_fixture_yields_the_initrd_window() {
        let tree = parse(VIRT_INITRD).expect("the initrd fixture parses");
        assert_eq!(tree.initrd(), Some(region(0x8420_0000, 0x40)));
    }

    #[test]
    fn the_totalsize_probe_reads_the_header_before_the_slice_exists() {
        let reported = declared_totalsize(VIRT).expect("the header reports a size") as usize;
        assert_eq!(reported, VIRT.len());
        assert!(parse(&VIRT[..reported]).is_ok());
        assert_eq!(declared_totalsize(&VIRT[..7]), None);
    }

    #[test]
    fn every_truncation_of_the_fixture_is_rejected() {
        for end in 0..VIRT.len() {
            assert!(parse(&VIRT[..end]).is_err(), "the prefix of length {end} must not parse");
        }
    }

    #[test]
    fn a_bad_magic_or_version_is_rejected() {
        let mut blob = VIRT.to_vec();
        blob[0] ^= 0xFF;
        assert_eq!(parse(&blob), Err(FdtError::BadMagic));
        let mut blob = VIRT.to_vec();
        blob[20..24].copy_from_slice(&15u32.to_be_bytes());
        assert_eq!(parse(&blob), Err(FdtError::BadVersion));
    }

    #[test]
    fn a_header_pointing_outside_the_blob_is_rejected() {
        let len = VIRT.len();
        let mut blob = VIRT.to_vec();
        put_into(&mut blob, 4, (len + 4096) as u32);
        assert_eq!(parse(&blob), Err(FdtError::BadHeader));
        let mut blob = VIRT.to_vec();
        put_into(&mut blob, 12, len as u32 + 1);
        assert_eq!(parse(&blob), Err(FdtError::BadHeader));
    }

    fn put_into(blob: &mut Vec<u8>, offset: usize, value: u32) {
        blob[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn a_bad_token_is_rejected() {
        let mut blob = synth(true);
        let struct_start = 56;
        put_into(&mut blob, struct_start, 7);
        assert_eq!(parse(&blob), Err(FdtError::BadToken));
    }

    #[test]
    fn an_unterminated_node_name_is_rejected() {
        let mut blob = synth(false);
        blob.truncate(61);
        blob[60] = b'x';
        put_into(&mut blob, 4, 61);
        put_into(&mut blob, 36, 5);
        put_into(&mut blob, 12, 61);
        put_into(&mut blob, 32, 0);
        assert_eq!(parse(&blob), Err(FdtError::Truncated));
    }

    #[test]
    fn a_missing_timebase_is_reported() {
        assert_eq!(parse(&synth(false)), Err(FdtError::MissingTimebase));
        assert!(parse(&synth(true)).is_ok());
    }

    #[test]
    fn a_reserve_map_without_its_terminator_is_rejected() {
        let mut blob = synth(true);
        put_into(&mut blob, 4, 72);
        put_into(&mut blob, 8, 80);
        put_into(&mut blob, 36, 24);
        for byte in blob.iter_mut().take(56).skip(40) {
            *byte = 0xFF;
        }
        assert_eq!(parse(&blob), Err(FdtError::BadReserveMap));
    }

    #[test]
    fn a_reserve_map_with_too_many_regions_is_rejected() {
        let entries = MAX_RESERVED_REGIONS + 1;
        let mut blob = vec![0u8; HEADER_BYTES + (entries + 1) * RESERVE_ENTRY_BYTES];
        let len = blob.len() as u32;
        put_into(&mut blob, 0, FDT_MAGIC);
        put_into(&mut blob, 4, len);
        put_into(&mut blob, 8, len);
        put_into(&mut blob, 12, len);
        put_into(&mut blob, 16, HEADER_BYTES as u32);
        put_into(&mut blob, 20, 17);
        for index in 0..entries {
            let start = HEADER_BYTES + index * RESERVE_ENTRY_BYTES;
            blob[start..start + 8].copy_from_slice(&0x9000_0000u64.to_be_bytes());
            blob[start + 8..start + 16].copy_from_slice(&0x1000u64.to_be_bytes());
        }
        assert_eq!(parse(&blob), Err(FdtError::TooManyReserved));
    }

    #[test]
    fn single_byte_mutations_never_panic() {
        let blob = VIRT.to_vec();
        let mut state = 0x2531_0111_u64;
        for round in 0..4000 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let offset = (state >> 33) as usize % blob.len();
            let mut mutated = blob.clone();
            mutated[offset] ^= 1 << ((state >> 28) as u8 % 8);
            let _ = parse(&mutated);
            let _ = round;
        }
    }
}


