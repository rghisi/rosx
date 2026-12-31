#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

pub const SERVICE_CLASS: &str = "cd";
pub const SERVICE_STEM: &str = "cdd";

pub const BLOCK_BYTES: u32 = 2048;
const SECTOR_BYTES: usize = 0x924;
const PVD_BLOCK: u64 = 16;
const MSF_BASE_LBA: u64 = 150;

const BUSYSTS: u8 = 0x80;
const DRQSTS: u8 = 0x40;
const RSLRRDY: u8 = 0x20;

const SETLOC: u8 = 2;
const READN: u8 = 6;
const STOP: u8 = 8;
const PAUSE: u8 = 9;
const INIT: u8 = 10;
const SETMODE: u8 = 14;

pub const SETMODE_SINGLE_924: u8 = 0x20;

const CAUSE_DATA_READY: u8 = 1;
const CAUSE_COMPLETE: u8 = 2;
const CAUSE_ACK: u8 = 3;
const CAUSE_ERROR: u8 = 5;

const MAX_RETRIES: u32 = 3;
const CAUSE_TIMEOUT_TICKS: u32 = 40;
const MAX_SKIPPED_CAUSES: u32 = 64;
const SPIN_BUDGET: u32 = 300_000;
const SPINS_PER_IRQ_BACKSTOP: u32 = 65_536;

const HINTMSK_ALL: u8 = 0x1f;
const HCLRCTL_ALL: u8 = 0x1f;
const HCLRCTL_LOW: u8 = 0x07;
const HCLRCTL_HIGH_MASK: u8 = 0x18;
const RESULT_CAP: usize = 16;

const PVD_TYPE_OFFSET: usize = 0;
const PVD_ID_OFFSET: usize = 1;
const PVD_VERSION_OFFSET: usize = 6;
const PVD_ID: &[u8; 5] = b"CD001";
const PVD_VERSION: u8 = 1;
const PVD_SPACE_OFFSET: usize = 80;
const PVD_ID_SPAN: core::ops::Range<usize> = 40..72;
const VOLUME_ID_FALLBACK: &str = "CD-ROM";

const MODE_ONE_DATA_OFFSET: usize = 4;
const MODE_DATA_OFFSET: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Bus,
    Timeout,
    Media,
}

pub trait CdPorts {
    fn read_status(&mut self) -> Result<u8, Fault>;
    fn read_result(&mut self) -> Result<u8, Fault>;
    fn read_data(&mut self) -> Result<u8, Fault>;
    fn write_param(&mut self, value: u8) -> Result<(), Fault>;
    fn write_command(&mut self, opcode: u8) -> Result<(), Fault>;
    fn write_hintmsk(&mut self, mask: u8) -> Result<(), Fault>;
    fn read_hintsts(&mut self) -> Result<u8, Fault>;
    fn write_hclrctl(&mut self, bits: u8) -> Result<(), Fault>;
    fn set_bfrd(&mut self, on: bool) -> Result<(), Fault>;
    fn wait_irq(&mut self) -> Result<(), Fault>;
    fn clear_kernel_irq(&mut self) -> Result<(), Fault>;
}

#[derive(Debug)]
pub struct Geometry {
    pub block_count: u64,
    pub block_size: u32,
    pub description: String,
}

pub struct CdDrive<P: CdPorts> {
    ports: P,
    scratch: Vec<u8>,
    stream_next: Option<u64>,
    stream_active: bool,
}

impl<P: CdPorts> CdDrive<P> {
    pub fn new(ports: P) -> CdDrive<P> {
        CdDrive {
            ports,
            scratch: Vec::new(),
            stream_next: None,
            stream_active: false,
        }
    }

    pub fn init(&mut self) -> Result<(), Fault> {
        self.ports.write_hclrctl(HCLRCTL_ALL)?;
        self.ports.write_hintmsk(HINTMSK_ALL)?;
        self.command(INIT, &[])?;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        self.expect_cause(CAUSE_COMPLETE)?;
        self.drain_result()?;
        Ok(())
    }

    pub fn set_mode(&mut self, mode: u8) -> Result<(), Fault> {
        self.command(SETMODE, &[mode])?;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        Ok(())
    }

    pub fn probe_geometry(&mut self) -> Result<Geometry, Fault> {
        let mut sector = alloc::vec![0u8; BLOCK_BYTES as usize];
        let read = self.read_block(PVD_BLOCK, &mut sector);
        let ended = self.end_read();
        read?;
        ended?;
        if sector[PVD_TYPE_OFFSET] != 1
            || &sector[PVD_ID_OFFSET..PVD_ID_OFFSET + 5] != PVD_ID
            || sector[PVD_VERSION_OFFSET] != PVD_VERSION
        {
            return Err(Fault::Media);
        }
        let space = u32::from_le_bytes(
            sector[PVD_SPACE_OFFSET..PVD_SPACE_OFFSET + 4]
                .try_into()
                .map_err(|_| Fault::Media)?,
        );
        if space == 0 {
            return Err(Fault::Media);
        }
        Ok(Geometry {
            block_count: u64::from(space),
            block_size: BLOCK_BYTES,
            description: volume_id(&sector[PVD_ID_SPAN]),
        })
    }

    pub fn read_block(&mut self, block: u64, out: &mut [u8]) -> Result<(), Fault> {
        let mut attempt = 0u32;
        loop {
            match self.transfer(block, out) {
                Ok(()) => return Ok(()),
                Err(Fault::Bus) => return Err(Fault::Bus),
                Err(fault) => {
                    attempt += 1;
                    if attempt > MAX_RETRIES {
                        return Err(fault);
                    }
                    self.stream_next = None;
                    self.stop()?;
                }
            }
        }
    }

    fn transfer(&mut self, block: u64, out: &mut [u8]) -> Result<(), Fault> {
        if self.stream_next == Some(block) {
            self.wait_sector()?;
            self.drain_sector()?;
            if &self.scratch[0..3] == &lba_to_msf(block) && out.len() == BLOCK_BYTES as usize {
                self.stream_next = Some(block + 1);
                self.copy_out(out);
                return Ok(());
            }
            self.abort_read()?;
            self.stream_next = None;
        }
        if self.stream_active {
            self.abort_read()?;
        }
        let seek = lba_to_msf(block);
        self.quiesce()?;
        self.command(SETLOC, &seek)?;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        self.command(READN, &[])?;
        self.stream_active = true;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        self.wait_sector()?;
        self.drain_sector()?;
        if &self.scratch[0..3] != &seek {
            return Err(Fault::Media);
        }
        if out.len() != BLOCK_BYTES as usize {
            return Err(Fault::Bus);
        }
        self.stream_next = Some(block + 1);
        self.copy_out(out);
        Ok(())
    }

    pub fn end_read(&mut self) -> Result<(), Fault> {
        self.stream_next = None;
        if self.stream_active {
            self.abort_read()?;
        }
        Ok(())
    }

    fn copy_out(&mut self, out: &mut [u8]) {
        let offset = if self.scratch[3] == 1 {
            MODE_ONE_DATA_OFFSET
        } else {
            MODE_DATA_OFFSET
        };
        out.copy_from_slice(&self.scratch[offset..offset + BLOCK_BYTES as usize]);
    }

    fn stop(&mut self) -> Result<(), Fault> {
        self.command(STOP, &[])?;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        self.stream_active = false;
        Ok(())
    }

    fn abort_read(&mut self) -> Result<(), Fault> {
        self.command(PAUSE, &[])?;
        self.expect_cause(CAUSE_ACK)?;
        self.drain_result()?;
        self.stream_active = false;
        Ok(())
    }

    fn command(&mut self, opcode: u8, params: &[u8]) -> Result<(), Fault> {
        for value in params {
            self.ports.write_param(*value)?;
        }
        self.ports.write_command(opcode)?;
        Ok(())
    }

    fn expect_cause(&mut self, expect: u8) -> Result<(), Fault> {
        let mut skipped = 0u32;
        loop {
            let cause = self.wait_cause()?;
            self.drain_result()?;
            if cause == expect {
                return Ok(());
            }
            if cause == CAUSE_ERROR {
                return Err(Fault::Media);
            }
            skipped += 1;
            if skipped > MAX_SKIPPED_CAUSES {
                return Err(Fault::Timeout);
            }
        }
    }

    fn wait_cause(&mut self) -> Result<u8, Fault> {
        let mut spins = 0u32;
        loop {
            let hintsts = self.ports.read_hintsts()?;
            let cause = hintsts & 0x07;
            if cause != 0 {
                self.ack(hintsts)?;
                self.ports.clear_kernel_irq()?;
                return Ok(cause);
            }
            spins += 1;
            if spins > SPIN_BUDGET {
                return Err(Fault::Timeout);
            }
            if spins % SPINS_PER_IRQ_BACKSTOP == 0 {
                self.ports.wait_irq()?;
            }
        }
    }

    fn wait_sector(&mut self) -> Result<(), Fault> {
        let mut spins = 0u32;
        let mut causes = 0u32;
        loop {
            let hintsts = self.ports.read_hintsts()?;
            let cause = hintsts & 0x07;
            if cause != 0 {
                self.ack(hintsts)?;
                self.ports.clear_kernel_irq()?;
                self.drain_result()?;
                if cause == CAUSE_ERROR {
                    return Err(Fault::Media);
                }
                if cause == CAUSE_DATA_READY {
                    return Ok(());
                }
                causes += 1;
                if causes > MAX_SKIPPED_CAUSES {
                    return Err(Fault::Timeout);
                }
                spins = 0;
                continue;
            }
            spins += 1;
            if spins > SPIN_BUDGET {
                return Err(Fault::Timeout);
            }
            if spins % SPINS_PER_IRQ_BACKSTOP == 0 {
                self.ports.wait_irq()?;
            }
        }
    }

    fn wait_data(&mut self) -> Result<(), Fault> {
        let mut spins = 0u32;
        loop {
            if self.ports.read_status()? & DRQSTS != 0 {
                return Ok(());
            }
            spins += 1;
            if spins > SPIN_BUDGET {
                return Err(Fault::Timeout);
            }
            if spins % SPINS_PER_IRQ_BACKSTOP == 0 {
                self.ports.wait_irq()?;
            }
        }
    }

    fn ack(&mut self, hintsts: u8) -> Result<(), Fault> {
        if hintsts & HCLRCTL_LOW != 0 {
            self.ports.write_hclrctl(HCLRCTL_LOW)?;
        }
        if hintsts & HCLRCTL_HIGH_MASK != 0 {
            self.ports.write_hclrctl(hintsts & HCLRCTL_HIGH_MASK)?;
        }
        Ok(())
    }

    fn quiesce(&mut self) -> Result<(), Fault> {
        self.ports.set_bfrd(false)?;
        let mut waits = 0u32;
        while self.ports.read_status()? & BUSYSTS != 0 {
            self.ports.wait_irq()?;
            waits += 1;
            if waits > CAUSE_TIMEOUT_TICKS {
                return Err(Fault::Timeout);
            }
        }
        let mut drained = 0u32;
        loop {
            let hintsts = self.ports.read_hintsts()?;
            if hintsts & 0x1f == 0 {
                return Ok(());
            }
            self.ack(hintsts)?;
            self.ports.clear_kernel_irq()?;
            self.drain_result()?;
            drained += 1;
            if drained > MAX_SKIPPED_CAUSES {
                return Err(Fault::Timeout);
            }
        }
    }

    fn drain_result(&mut self) -> Result<(), Fault> {
        let mut count = 0usize;
        while self.ports.read_status()? & RSLRRDY != 0 && count < RESULT_CAP {
            self.ports.read_result()?;
            count += 1;
        }
        Ok(())
    }

    fn drain_sector(&mut self) -> Result<(), Fault> {
        self.ports.set_bfrd(false)?;
        self.ports.set_bfrd(true)?;
        if let Err(fault) = self.wait_data() {
            self.ports.set_bfrd(false)?;
            return Err(fault);
        }
        let ports = &mut self.ports;
        let scratch = &mut self.scratch;
        if scratch.len() != SECTOR_BYTES {
            scratch.clear();
            scratch.resize(SECTOR_BYTES, 0);
        }
        for slot in scratch.iter_mut() {
            match ports.read_data() {
                Ok(byte) => *slot = byte,
                Err(fault) => {
                    ports.set_bfrd(false)?;
                    return Err(fault);
                }
            }
        }
        let status = ports.read_status();
        let hintsts = ports.read_hintsts();
        ports.set_bfrd(false)?;
        let status = status?;
        let hintsts = hintsts?;
        if status & DRQSTS != 0 || hintsts & 0x07 == CAUSE_DATA_READY {
            return Err(Fault::Media);
        }
        Ok(())
    }
}

fn lba_to_msf(block: u64) -> [u8; 3] {
    let lba = block + MSF_BASE_LBA;
    let minutes = lba / 4500;
    let seconds = (lba / 75) % 60;
    let frames = lba % 75;
    [
        bcd(minutes as u8),
        bcd(seconds as u8),
        bcd(frames as u8),
    ]
}

fn bcd(value: u8) -> u8 {
    value / 10 * 16 + value % 10
}

fn volume_id(span: &[u8]) -> String {
    let end = span
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace() && *byte != 0)
        .map_or(0, |position| position + 1);
    let trimmed = core::str::from_utf8(&span[..end])
        .unwrap_or(VOLUME_ID_FALLBACK)
        .trim();
    if trimmed.is_empty() {
        String::from(VOLUME_ID_FALLBACK)
    } else {
        String::from(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::vec;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Step {
        Param(u8),
        Command(u8),
        Hintmsk(u8),
        Hclrctl(u8),
        Bfrd(bool),
        Hintsts,
        Result,
        Data,
        Status,
        WaitIrq,
        ClearKernel,
    }

    struct FakeDrive {
        steps: Vec<Step>,
        status_bits: u8,
        busy: u32,
        latched: u8,
        data_ready: bool,
        fail_data: bool,
        latch_on_drain: Option<u8>,
        sticky_pending: bool,
        causes: VecDeque<u8>,
        results: Vec<u8>,
        sector: Vec<u8>,
        sectors: VecDeque<Vec<u8>>,
        sector_position: usize,
    }

    impl FakeDrive {
        fn new() -> FakeDrive {
            FakeDrive {
                steps: Vec::new(),
                status_bits: 0x18,
                busy: 0,
                latched: 0,
                data_ready: false,
                fail_data: false,
                latch_on_drain: None,
                sticky_pending: false,
                causes: VecDeque::new(),
                results: Vec::new(),
                sector: vec![0; SECTOR_BYTES],
                sectors: VecDeque::new(),
                sector_position: 0,
            }
        }

        fn queue_causes(&mut self, causes: &[u8]) -> &mut FakeDrive {
            self.causes.extend(causes.iter().copied());
            self
        }

        fn offer_sector(&mut self, data: &[u8]) -> &mut FakeDrive {
            let mut sector = Vec::new();
            sector.extend_from_slice(data);
            sector.resize(SECTOR_BYTES, 0);
            self.sectors.push_back(sector);
            self
        }

        fn deliver_next_sector(&mut self) {
            if let Some(sector) = self.sectors.pop_front() {
                self.sector = sector;
                self.sector_position = 0;
            }
        }

        fn commands(&self) -> Vec<u8> {
            self.steps
                .iter()
                .filter_map(|step| match step {
                    Step::Command(opcode) => Some(*opcode),
                    _ => None,
                })
                .collect()
        }

        fn count_commands(&self, opcode: u8) -> usize {
            self.commands().iter().filter(|found| **found == opcode).count()
        }
    }

    impl CdPorts for FakeDrive {
        fn read_status(&mut self) -> Result<u8, Fault> {
            self.steps.push(Step::Status);
            if self.busy != 0 {
                self.busy -= 1;
                return Ok(self.status_bits | BUSYSTS);
            }
            let mut status = self.status_bits;
            if !self.results.is_empty() {
                status |= RSLRRDY;
            }
            if self.data_ready {
                status |= DRQSTS;
            }
            Ok(status)
        }

        fn read_result(&mut self) -> Result<u8, Fault> {
            self.steps.push(Step::Result);
            if self.results.is_empty() {
                return Err(Fault::Bus);
            }
            Ok(self.results.remove(0))
        }

        fn read_data(&mut self) -> Result<u8, Fault> {
            self.steps.push(Step::Data);
            if self.fail_data {
                return Err(Fault::Bus);
            }
            let byte = *self.sector.get(self.sector_position).ok_or(Fault::Bus)?;
            self.sector_position += 1;
            if let Some(cause) = self.latch_on_drain {
                if self.sector_position == SECTOR_BYTES / 2 {
                    if cause != 0 {
                        self.latched = cause;
                    }
                    self.latch_on_drain = None;
                    self.data_ready = true;
                    self.deliver_next_sector();
                }
            }
            if self.sector_position >= self.sector.len() {
                self.data_ready = false;
            }
            Ok(byte)
        }

        fn write_param(&mut self, value: u8) -> Result<(), Fault> {
            self.steps.push(Step::Param(value));
            Ok(())
        }

        fn write_command(&mut self, opcode: u8) -> Result<(), Fault> {
            self.steps.push(Step::Command(opcode));
            Ok(())
        }

        fn write_hintmsk(&mut self, mask: u8) -> Result<(), Fault> {
            self.steps.push(Step::Hintmsk(mask));
            Ok(())
        }

        fn read_hintsts(&mut self) -> Result<u8, Fault> {
            self.steps.push(Step::Hintsts);
            Ok(if self.latched == 0 { 0xe0 } else { self.latched | 0xe0 })
        }

        fn write_hclrctl(&mut self, bits: u8) -> Result<(), Fault> {
            self.steps.push(Step::Hclrctl(bits));
            self.latched &= !bits;
            Ok(())
        }

        fn set_bfrd(&mut self, on: bool) -> Result<(), Fault> {
            self.steps.push(Step::Bfrd(on));
            if on {
                self.sector_position = 0;
                if self.sticky_pending {
                    self.data_ready = true;
                }
            }
            Ok(())
        }

        fn wait_irq(&mut self) -> Result<(), Fault> {
            self.steps.push(Step::WaitIrq);
            if let Some(cause) = self.causes.pop_front() {
                self.latched = cause;
                if cause == CAUSE_DATA_READY {
                    self.data_ready = true;
                    self.deliver_next_sector();
                }
            }
            Ok(())
        }

        fn clear_kernel_irq(&mut self) -> Result<(), Fault> {
            self.steps.push(Step::ClearKernel);
            Ok(())
        }
    }

    fn pvd_bytes(space: u32, id: &str) -> Vec<u8> {
        let mut sector = vec![0; BLOCK_BYTES as usize];
        sector[0] = 1;
        sector[1..6].copy_from_slice(b"CD001");
        sector[6] = 1;
        sector[PVD_SPACE_OFFSET..PVD_SPACE_OFFSET + 4].copy_from_slice(&space.to_le_bytes());
        let id_bytes = id.as_bytes();
        sector[PVD_ID_SPAN.start..PVD_ID_SPAN.start + id_bytes.len()].copy_from_slice(id_bytes);
        sector
    }

    fn wrapped(seek: [u8; 3], payload: &[u8]) -> Vec<u8> {
        let mut sector = vec![0; SECTOR_BYTES];
        sector[0..3].copy_from_slice(&seek);
        sector[3] = 2;
        sector[6] = 8;
        sector[12..12 + payload.len()].copy_from_slice(payload);
        sector
    }

    fn script_read(fake: &mut FakeDrive, block: u64, payload: &[u8]) {
        let seek = lba_to_msf(block);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
        fake.offer_sector(&wrapped(seek, payload));
    }

    #[test]
    fn end_read_pauses_an_active_read_and_is_quiet_when_the_drive_is_idle() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read");
        assert!(drive.stream_active);
        drive.ports.queue_causes(&[CAUSE_ACK]);
        drive.end_read().expect("end");
        assert!(!drive.stream_active);
        assert_eq!(drive.stream_next, None, "an ended stream is never continued");
        assert_eq!(drive.ports.count_commands(PAUSE), 1);
        drive.end_read().expect("a second end is quiet");
        assert_eq!(drive.ports.count_commands(PAUSE), 1);
    }

    #[test]
    fn a_failed_read_leaves_the_stream_active_so_end_read_cleans_it_up() {
        let mut fake = FakeDrive::new();
        let mut wrong = vec![0; SECTOR_BYTES];
        wrong[0..3].copy_from_slice(&[0x00, 0x02, 0x17]);
        wrong[3] = 2;
        let mut causes = Vec::new();
        for attempt in 0..=MAX_RETRIES {
            causes.extend([CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
            if attempt < MAX_RETRIES {
                causes.push(CAUSE_ACK);
            }
        }
        fake.causes.extend(causes);
        fake.offer_sector(&wrong);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        let fault = drive.read_block(16, &mut out).expect_err("media");
        assert_eq!(fault, Fault::Media);
        assert!(
            drive.stream_active,
            "the last failed read left the drive reading; end_read must stop it"
        );
        drive.ports.queue_causes(&[CAUSE_ACK]);
        drive.end_read().expect("end");
        assert!(!drive.stream_active);
    }

    #[test]
    fn lba_to_msf_pins_the_m0_vectors_and_the_carry() {
        assert_eq!(lba_to_msf(16), [0x00, 0x02, 0x16]);
        assert_eq!(lba_to_msf(33), [0x00, 0x02, 0x33]);
        assert_eq!(lba_to_msf(0), [0x00, 0x02, 0x00]);
        assert_eq!(lba_to_msf(4349), [0x00, 0x59, 0x74]);
        assert_eq!(lba_to_msf(4350), [0x01, 0x00, 0x00]);
        assert_eq!(bcd(0), 0x00);
        assert_eq!(bcd(16), 0x16);
        assert_eq!(bcd(59), 0x59);
    }

    #[test]
    fn init_writes_the_flush_and_mask_before_the_init_command() {
        let mut fake = FakeDrive::new();
        fake.queue_causes(&[CAUSE_ACK, CAUSE_COMPLETE]);
        fake.results.push(0x51);
        let mut drive = CdDrive::new(fake);
        drive.init().expect("init");
        let steps = &drive.ports.steps;
        assert_eq!(steps[0], Step::Hclrctl(HCLRCTL_ALL));
        assert_eq!(steps[1], Step::Hintmsk(0x1f));
        assert_eq!(drive.ports.commands(), vec![INIT]);
        assert!(steps.contains(&Step::Result));
        assert!(steps.contains(&Step::ClearKernel));
    }

    #[test]
    fn set_mode_writes_its_parameter_before_the_opcode() {
        let mut fake = FakeDrive::new();
        fake.queue_causes(&[CAUSE_ACK]);
        let mut drive = CdDrive::new(fake);
        drive.set_mode(SETMODE_SINGLE_924).expect("set mode");
        let steps = &drive.ports.steps;
        assert!(steps.contains(&Step::Param(SETMODE_SINGLE_924)));
        let param_at = steps
            .iter()
            .position(|step| *step == Step::Param(SETMODE_SINGLE_924))
            .expect("the parameter is written");
        let command_at = steps
            .iter()
            .position(|step| *step == Step::Command(SETMODE))
            .expect("the opcode follows");
        assert!(param_at < command_at);
    }

    #[test]
    fn read_block_sends_setloc_then_readn_and_copies_the_data_without_pausing() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read");
        assert_eq!(drive.ports.commands(), vec![SETLOC, READN]);
        let params: Vec<u8> = drive
            .ports
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Param(value) => Some(*value),
                _ => None,
            })
            .collect();
        assert_eq!(params, vec![0x00, 0x02, 0x16]);
        assert_eq!(out[0], 0x5a);
        assert!(drive.ports.steps.contains(&Step::Bfrd(true)));
        assert!(drive.ports.steps.contains(&Step::Bfrd(false)));
        assert!(drive.ports.steps.contains(&Step::ClearKernel));
    }

    #[test]
    fn a_continuation_waits_for_a_fresh_cause_instead_of_draining_the_stale_pending() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("first block");
        assert_eq!(out[0], 0x5a);
        drive.ports.sticky_pending = true;
        drive.ports.offer_sector(&wrapped(
            lba_to_msf(17),
            &vec![0xa5; BLOCK_BYTES as usize],
        ));
        drive.ports.queue_causes(&[CAUSE_DATA_READY]);
        drive.read_block(17, &mut out).expect("continuation");
        assert_eq!(
            out[0], 0xa5,
            "arm re-exposes the just-read sector; only a fresh DataReady cause delivers the next block"
        );
        assert_eq!(
            drive.ports.commands(),
            vec![SETLOC, READN],
            "waiting for the fresh cause on the live stream re-seeks nothing"
        );
    }

    #[test]
    fn a_sequential_continuation_with_an_empty_fifo_waits_for_a_cause() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("first block");
        drive
            .ports
            .offer_sector(&wrapped(lba_to_msf(17), &vec![0xa5; BLOCK_BYTES as usize]));
        drive.ports.queue_causes(&[CAUSE_DATA_READY]);
        drive.read_block(17, &mut out).expect("continuation");
        assert_eq!(out[0], 0xa5);
        assert_eq!(
            drive.ports.commands(),
            vec![SETLOC, READN],
            "the empty fifo waits on the live stream instead of re-seeking"
        );
    }

    #[test]
    fn a_read_after_end_read_reseeks_instead_of_continuing_a_dead_stream() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("first block");
        drive.ports.queue_causes(&[CAUSE_ACK]);
        drive.end_read().expect("end");
        drive
            .ports
            .offer_sector(&wrapped(lba_to_msf(17), &vec![0xa5; BLOCK_BYTES as usize]));
        drive
            .ports
            .queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
        drive.read_block(17, &mut out).expect("second block");
        assert_eq!(out[0], 0xa5);
        assert_eq!(
            drive.ports.commands(),
            vec![SETLOC, READN, PAUSE, SETLOC, READN],
            "the ended stream is not continued; the next read seeks fresh"
        );
    }

    #[test]
    fn a_jump_aborts_the_active_read_with_a_pause_ack_before_the_new_seek() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("first block");
        drive
            .ports
            .offer_sector(&wrapped(lba_to_msf(33), &vec![0x3c; BLOCK_BYTES as usize]));
        drive.ports.queue_causes(&[
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_DATA_READY,
        ]);
        drive.read_block(33, &mut out).expect("jump");
        assert_eq!(out[0], 0x3c);
        assert_eq!(
            drive.ports.commands(),
            vec![SETLOC, READN, PAUSE, SETLOC, READN],
            "the jump aborts with an ack-only Pause, then seeks fresh"
        );
    }

    #[test]
    fn a_continuation_that_finds_a_foreign_header_reseeks_instead_of_trusting_the_fifo() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("first block");
        drive.ports.offer_sector(&wrapped(
            lba_to_msf(18),
            &vec![0xff; BLOCK_BYTES as usize],
        ));
        drive.ports.offer_sector(&wrapped(
            lba_to_msf(17),
            &vec![0xa5; BLOCK_BYTES as usize],
        ));
        drive.ports.queue_causes(&[
            CAUSE_DATA_READY,
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_DATA_READY,
        ]);
        drive.read_block(17, &mut out).expect("re-seek");
        assert_eq!(out[0], 0xa5, "the re-seek delivers the requested block");
        assert_eq!(
            drive.ports.commands(),
            vec![SETLOC, READN, PAUSE, SETLOC, READN],
            "the foreign header aborts the read and re-seeks at the request"
        );
        assert_eq!(drive.ports.count_commands(SETLOC), 2);
        assert_eq!(drive.ports.count_commands(PAUSE), 1);
    }

    #[test]
    fn a_stuck_busy_drive_times_out_before_any_command() {
        let mut fake = FakeDrive::new();
        fake.busy = CAUSE_TIMEOUT_TICKS + 10;
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        let fault = drive.read_block(16, &mut out).expect_err("timeout");
        assert_eq!(fault, Fault::Timeout);
        assert_eq!(drive.ports.count_commands(SETLOC), 0);
    }

    #[test]
    fn a_wrong_header_retries_three_times_then_reports_media() {
        let mut fake = FakeDrive::new();
        let mut wrong = vec![0; SECTOR_BYTES];
        wrong[0..3].copy_from_slice(&[0x00, 0x02, 0x17]);
        wrong[3] = 2;
        let mut causes = Vec::new();
        for attempt in 0..=MAX_RETRIES {
            causes.extend([CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
            if attempt < MAX_RETRIES {
                causes.push(CAUSE_ACK);
            }
        }
        fake.causes.extend(causes);
        fake.offer_sector(&wrong);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        let fault = drive.read_block(16, &mut out).expect_err("media");
        assert_eq!(fault, Fault::Media);
        assert_eq!(drive.ports.count_commands(SETLOC), 1 + MAX_RETRIES as usize);
        assert_eq!(drive.ports.count_commands(READN), 1 + MAX_RETRIES as usize);
        assert_eq!(drive.ports.count_commands(STOP), MAX_RETRIES as usize);
    }

    #[test]
    fn an_error_cause_retries_with_a_stop_before_succeeding() {
        let mut fake = FakeDrive::new();
        fake.queue_causes(&[CAUSE_ERROR]);
        fake.queue_causes(&[CAUSE_ACK]);
        script_read(&mut fake, 33, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(33, &mut out).expect("read after retry");
        assert_eq!(out[0], 0x5a);
        assert_eq!(drive.ports.count_commands(STOP), 1);
        assert_eq!(drive.ports.count_commands(SETLOC), 2);
    }

    #[test]
    fn a_cause_that_never_latches_exhausts_the_spin_budget() {
        let fake = FakeDrive::new();
        let mut drive = CdDrive::new(fake);
        let fault = drive.init().expect_err("timeout");
        assert_eq!(fault, Fault::Timeout);
    }

    #[test]
    fn a_stray_complete_from_an_earlier_abort_is_skipped_by_the_sector_wait() {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(16);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_COMPLETE, CAUSE_DATA_READY]);
        fake.offer_sector(&wrapped(seek, &vec![0x5a; BLOCK_BYTES as usize]));
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read past the stray cause");
        assert_eq!(out[0], 0x5a);
    }

    #[test]
    fn the_sector_wait_returns_on_data_ready_without_waiting_for_an_irq() {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(16);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
        fake.offer_sector(&wrapped(seek, &vec![0x5a; BLOCK_BYTES as usize]));
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read with data already pending");
        assert_eq!(out[0], 0x5a);
        let steps = &drive.ports.steps;
        let armed = steps
            .iter()
            .position(|step| *step == Step::Bfrd(true))
            .expect("the buffer read is armed");
        let first_data = steps
            .iter()
            .position(|step| *step == Step::Data)
            .expect("the sector is drained");
        assert!(!steps[armed..first_data].contains(&Step::WaitIrq));
    }

    fn assert_mid_drain_splice_retries(cause: u8) {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(16);
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
        fake.offer_sector(&wrapped(seek, &vec![0xa5; BLOCK_BYTES as usize]));
        fake.offer_sector(&wrapped(seek, &vec![0xa5; BLOCK_BYTES as usize]));
        fake.latch_on_drain = Some(cause);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read after the mid-drain retry");
        assert_eq!(out[0], 0xa5, "the retried read delivers the requested block");
        assert!(out.iter().all(|byte| *byte == 0xa5), "no spliced bytes survive");
        assert_eq!(drive.ports.count_commands(STOP), 1);
        assert_eq!(drive.ports.count_commands(SETLOC), 2);
    }

    #[test]
    fn a_data_ready_cause_that_lands_mid_drain_reports_media_and_retries() {
        assert_mid_drain_splice_retries(CAUSE_DATA_READY);
    }

    #[test]
    fn unread_data_that_lands_mid_drain_reports_media_and_retries() {
        assert_mid_drain_splice_retries(0);
    }

    #[test]
    fn a_data_read_error_disarms_the_buffer() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        fake.fail_data = true;
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        assert_eq!(drive.read_block(16, &mut out), Err(Fault::Bus));
        assert_eq!(drive.ports.steps.last(), Some(&Step::Bfrd(false)));
    }

    #[test]
    fn sector_drain_arms_after_the_fresh_cause_and_checks_before_disarming() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read");
        let steps = &drive.ports.steps;
        let armed = steps
            .iter()
            .position(|step| *step == Step::Bfrd(true))
            .expect("the buffer read is armed");
        let first_data = steps
            .iter()
            .position(|step| *step == Step::Data)
            .expect("the sector is drained");
        assert!(steps[..armed].contains(&Step::ClearKernel));
        assert!(!steps[armed..first_data].contains(&Step::ClearKernel));
        assert_eq!(steps[armed - 1], Step::Bfrd(false));
        let disarmed = steps
            .iter()
            .rposition(|step| *step == Step::Bfrd(false))
            .expect("the buffer read is disarmed");
        let status = steps[..disarmed]
            .iter()
            .rposition(|step| *step == Step::Status)
            .expect("status is read after the copy");
        assert!(status > first_data);
        let hintsts = steps[..disarmed]
            .iter()
            .rposition(|step| *step == Step::Hintsts)
            .expect("the pending cause is checked after the copy");
        assert!(hintsts > first_data);
    }

    #[test]
    fn a_stale_data_request_alone_does_not_end_the_sector_wait() {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(16);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY]);
        fake.offer_sector(&wrapped(seek, &vec![0x5a; BLOCK_BYTES as usize]));
        fake.data_ready = true;
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read once the cause arrives");
        assert_eq!(out[0], 0x5a);
        let steps = &drive.ports.steps;
        let armed = steps
            .iter()
            .position(|step| *step == Step::Bfrd(true))
            .expect("the buffer read is armed");
        let first_data = steps
            .iter()
            .position(|step| *step == Step::Data)
            .expect("the sector is drained");
        assert!(
            steps[..armed].contains(&Step::WaitIrq),
            "a stale data request cannot satisfy the fresh-cause wait"
        );
        assert!(
            !steps[armed..first_data].contains(&Step::WaitIrq),
            "once the fresh sector is armed, its data is copied without another wait"
        );
    }

    #[test]
    fn an_error_cause_during_the_sector_wait_reports_media_and_retries() {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(16);
        fake.queue_causes(&[
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_ERROR,
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_ACK,
            CAUSE_DATA_READY,
        ]);
        fake.offer_sector(&wrapped(seek, &vec![0x5a; BLOCK_BYTES as usize]));
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read after the error retry");
        assert_eq!(out[0], 0x5a);
        assert_eq!(drive.ports.count_commands(STOP), 1);
        assert_eq!(drive.ports.count_commands(SETLOC), 2);
    }

    #[test]
    fn quiesce_acks_a_cause_latched_before_the_first_command() {
        let mut fake = FakeDrive::new();
        fake.latched = CAUSE_DATA_READY;
        script_read(&mut fake, 16, &vec![0x5a; BLOCK_BYTES as usize]);
        let mut drive = CdDrive::new(fake);
        let mut out = [0u8; BLOCK_BYTES as usize];
        drive.read_block(16, &mut out).expect("read after quiesce");
        assert_eq!(out[0], 0x5a);
        assert!(drive.ports.count_commands(SETLOC) == 1);
    }

    #[test]
    fn probe_geometry_reads_the_pvd_and_reports_the_volume() {
        let mut fake = FakeDrive::new();
        script_read(&mut fake, PVD_BLOCK, &pvd_bytes(1179, "ROSXPSX"));
        fake.queue_causes(&[CAUSE_ACK]);
        let mut drive = CdDrive::new(fake);
        let geometry = drive.probe_geometry().expect("geometry");
        assert_eq!(geometry.block_count, 1179);
        assert_eq!(geometry.block_size, BLOCK_BYTES);
        assert_eq!(geometry.description, "ROSXPSX");
    }

    #[test]
    fn probe_geometry_refuses_a_foreign_pvd() {
        let mut fake = FakeDrive::new();
        let seek = lba_to_msf(PVD_BLOCK);
        fake.queue_causes(&[CAUSE_ACK, CAUSE_ACK, CAUSE_DATA_READY, CAUSE_ACK]);
        fake.offer_sector(&wrapped(seek, &[9u8; BLOCK_BYTES as usize]));
        let mut drive = CdDrive::new(fake);
        let fault = drive.probe_geometry().expect_err("media");
        assert_eq!(fault, Fault::Media);
    }

    #[test]
    fn the_volume_id_trims_padding_and_falls_back_when_empty() {
        let mut span = [b' '; 32];
        span[..7].copy_from_slice(b"ROSXPSX");
        assert_eq!(volume_id(&span), "ROSXPSX");
        let blank = [0u8; 32];
        assert_eq!(volume_id(&blank), "CD-ROM");
    }
}
