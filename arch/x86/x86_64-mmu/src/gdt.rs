use core::ptr::{addr_of, addr_of_mut};

use kernel::once::Once;
use x86_64::instructions::tables::load_tss;
use x86_64::structures::gdt::{Descriptor, SegmentSelector};
use x86_64::structures::tss::TaskStateSegment;
use x86_64::{PrivilegeLevel, VirtAddr};

const IST_STACK_BYTES: usize = 16 * 1024;
const TSS_SELECTOR_INDEX: u16 = 5;

static mut TSS: TaskStateSegment = TaskStateSegment::new();
static mut FAULT_STACK: [u128; IST_STACK_BYTES / 16] = [0; IST_STACK_BYTES / 16];
static mut DOUBLE_FAULT_STACK: [u128; IST_STACK_BYTES / 16] = [0; IST_STACK_BYTES / 16];
static INIT: Once<()> = Once::new();

unsafe extern "C" {
    static mut tss_descriptor_low: u64;
    static mut tss_descriptor_high: u64;
    fn reload_gdt();
}

/// Builds the writable TSS descriptor and installs the two fault IST stacks.
/// See docs/rationale/x86-64-mmu-fault-stacks.md.
pub fn init() {
    INIT.get_or_init(|| {
        unsafe {
            addr_of_mut!(TSS).write(TaskStateSegment::new());
            let tss = &mut *addr_of_mut!(TSS);
            tss.interrupt_stack_table[0] = VirtAddr::new(
                addr_of_mut!(FAULT_STACK) as u64 + IST_STACK_BYTES as u64,
            );
            tss.interrupt_stack_table[1] = VirtAddr::new(
                addr_of_mut!(DOUBLE_FAULT_STACK) as u64 + IST_STACK_BYTES as u64,
            );
            let Descriptor::SystemSegment(low, high) =
                Descriptor::tss_segment_unchecked(addr_of!(TSS))
            else {
                unreachable!()
            };
            addr_of_mut!(tss_descriptor_low).write_volatile(low);
            addr_of_mut!(tss_descriptor_high).write_volatile(high);
            reload_gdt();
            load_tss(SegmentSelector::new(
                TSS_SELECTOR_INDEX,
                PrivilegeLevel::Ring0,
            ));
        }
    });
}
