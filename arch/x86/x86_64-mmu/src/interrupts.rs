use crate::cpu::syscall_handler_entry;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering::Relaxed;
use kernel::once::Once;
use kernel::platform::interrupt::{self, InterruptController};
use kernel::platform::cpu::Cpu;
use kernel::kernel::{kernel, request_resched};
use usrlib::println;
use x86_64::instructions::port::Port;
use x86_64::registers::control::Cr2;
use x86_64::registers::rflags::RFlags;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};
use x86_64_generic::interrupt_controller::PicController;

const SYSCALL_VECTOR: u8 = 0x80;
const HIGHER_HALF_WINDOW: u64 = 0xFFFF_8000_0000_0000;

const PIT_FREQUENCY: u32 = 1_193_182;
const TICK_RATE_HZ: u32 = 100;
const PIT_DIVISOR: u16 = (PIT_FREQUENCY / TICK_RATE_HZ) as u16;
const MS_PER_TICK: u64 = 10;

pub(crate) static SYSTEM_TIME_MS: AtomicU64 = AtomicU64::new(0);
static USING_LOCAL_APIC: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
enum InterruptIndex {
    Timer = PicController::VECTOR_BASE,
    Keyboard = PicController::VECTOR_BASE + 1,
}

impl InterruptIndex {
    fn as_u8(self) -> u8 {
        self as u8
    }

    fn as_irq(self) -> u32 {
        (self.as_u8() - PicController::VECTOR_BASE) as u32
    }
}

static IDT: Once<InterruptDescriptorTable> = Once::new();
static FAULT_HANDLERS: Once<()> = Once::new();
static KERNEL_READY: AtomicBool = AtomicBool::new(false);

macro_rules! irq_event_handlers {
    ($($name:ident => $irq:expr;)*) => {
        $(
            extern "x86-interrupt" fn $name(_stack_frame: InterruptStackFrame) {
                interrupt::dispatch_irq($irq);
            }
        )*

        fn install_irq_event_vectors(idt: &mut InterruptDescriptorTable) {
            $(
                idt[PicController::VECTOR_BASE + $irq].set_handler_fn($name);
            )*
        }
    };
}

irq_event_handlers! {
    irq3_interrupt_handler => 3;
    irq4_interrupt_handler => 4;
    irq5_interrupt_handler => 5;
    irq6_interrupt_handler => 6;
    irq7_interrupt_handler => 7;
    irq8_interrupt_handler => 8;
    irq9_interrupt_handler => 9;
    irq10_interrupt_handler => 10;
    irq11_interrupt_handler => 11;
    irq12_interrupt_handler => 12;
    irq13_interrupt_handler => 13;
    irq14_interrupt_handler => 14;
    irq15_interrupt_handler => 15;
}

fn halt_forever() -> ! {
    let cpu = crate::cpu::X86_64::new();
    loop {
        cpu.halt();
    }
}

fn report_fault(
    vector: u8,
    error: u64,
    address: u64,
    frame: &InterruptStackFrame,
    task: &str,
    app: bool,
) {
    kernel::kprintln!(
        "[FAULT] vector={} error=0x{:x} addr=0x{:x} rip=0x{:x} task={}",
        vector,
        error,
        address,
        frame.instruction_pointer.as_u64(),
        task
    );
    if app {
        kernel::kprintln!("[FAULT] app fault, ending program");
    } else {
        kernel::kprintln!("[FAULT] kernel fault, halting");
    }
}

fn handle_fault(vector: u8, error: u64, address: u64, frame: &InterruptStackFrame) -> ! {
    if vector == 14 {
        crate::page_guard::report_guard_fault(address);
    }
    let app = vector != 8
        && KERNEL_READY.load(Relaxed)
        && frame.instruction_pointer.as_u64() < HIGHER_HALF_WINDOW
        && (frame.cpu_flags.contains(RFlags::INTERRUPT_FLAG) || kernel().current_task_is_user());
    if app {
        let task = kernel().current_task_name();
        report_fault(vector, error, address, frame, task.as_str(), true);
        kernel().end_faulting_program(system::exit::faulted_status())
    } else {
        report_fault(vector, error, address, frame, "kernel", false);
        halt_forever()
    }
}

extern "x86-interrupt" fn divide_error_handler(frame: InterruptStackFrame) {
    handle_fault(0, 0, 0, &frame);
}

extern "x86-interrupt" fn invalid_opcode_handler(frame: InterruptStackFrame) {
    handle_fault(6, 0, 0, &frame);
}

extern "x86-interrupt" fn double_fault_handler(
    frame: InterruptStackFrame,
    error: u64,
) -> ! {
    handle_fault(8, error, Cr2::read_raw(), &frame)
}

extern "x86-interrupt" fn stack_segment_fault_handler(
    frame: InterruptStackFrame,
    error: u64,
) {
    handle_fault(12, error, 0, &frame);
}

extern "x86-interrupt" fn general_protection_fault_handler(
    frame: InterruptStackFrame,
    error: u64,
) {
    handle_fault(13, error, 0, &frame);
}

extern "x86-interrupt" fn page_fault_handler(
    frame: InterruptStackFrame,
    error: PageFaultErrorCode,
) {
    handle_fault(14, error.bits(), Cr2::read_raw(), &frame);
}

fn build_idt() -> InterruptDescriptorTable {
    let mut idt = InterruptDescriptorTable::new();
    idt[InterruptIndex::Timer.as_u8()].set_handler_fn(timer_interrupt_handler);
    idt[InterruptIndex::Keyboard.as_u8()].set_handler_fn(keyboard_interrupt_handler);
    install_irq_event_vectors(&mut idt);
    idt[SYSCALL_VECTOR].set_handler_fn(syscall_handler);

    unsafe {
        idt.divide_error
            .set_handler_fn(divide_error_handler)
            .set_stack_index(0);
        idt.invalid_opcode
            .set_handler_fn(invalid_opcode_handler)
            .set_stack_index(0);
        idt.double_fault
            .set_handler_fn(double_fault_handler)
            .set_stack_index(1);
        idt.stack_segment_fault
            .set_handler_fn(stack_segment_fault_handler)
            .set_stack_index(0);
        idt.general_protection_fault
            .set_handler_fn(general_protection_fault_handler)
            .set_stack_index(0);
        idt.page_fault
            .set_handler_fn(page_fault_handler)
            .set_stack_index(0);
        idt[SYSCALL_VECTOR]
            .set_handler_addr(core::mem::transmute(syscall_handler_entry as *const ()));
    }

    idt
}

pub fn init_fault_handlers() {
    FAULT_HANDLERS.get_or_init(|| {
        crate::gdt::init();
        IDT.get_or_init(build_idt).load();
    });
}

pub fn init() {
    init_fault_handlers();
    if x86_64_generic::apic::cpu_supports_local_apic() {
        kernel::kprintln!("[KERNEL] Interrupt controller: Local APIC + I/O APIC");
        USING_LOCAL_APIC.store(true, Relaxed);
        interrupt::install::<x86_64_generic::apic::LocalApic>();
    } else {
        kernel::kprintln!("[KERNEL] Interrupt controller: 8259 PIC");
        interrupt::install::<PicController>();
    }
    let _ = interrupt::register_handler(InterruptIndex::Timer.as_irq(), timer_handler);
    let _ = interrupt::register_handler(InterruptIndex::Keyboard.as_irq(), keyboard_handler);
    KERNEL_READY.store(true, Relaxed);
}

pub fn enable_keyboard() {
    unsafe {
        let mut port: Port<u8> = Port::new(0x60);
        let _: u8 = port.read();
    }
    let _ = interrupt::unmask(InterruptIndex::Keyboard.as_irq());
}

pub fn enable_timer() {
    if USING_LOCAL_APIC.load(Relaxed) {
        x86_64_generic::apic::arm_periodic_tick(MS_PER_TICK as u32);
    } else {
        set_frequency_to_100hz();
        let _ = interrupt::unmask(InterruptIndex::Timer.as_irq());
    }
}

fn set_frequency_to_100hz() {
    unsafe {
        let mut command: Port<u8> = Port::new(0x43);
        let mut data: Port<u8> = Port::new(0x40);

        command.write(0x36);

        data.write((PIT_DIVISOR & 0xFF) as u8);
        data.write((PIT_DIVISOR >> 8) as u8);
    }
}

extern "x86-interrupt" fn timer_interrupt_handler(_stack_frame: InterruptStackFrame) {
    interrupt::dispatch_irq(InterruptIndex::Timer.as_irq());
    kernel().maybe_resched();
}

const KEYBOARD_PORT: u16 = 0x60;

fn timer_handler(_irq: u32) {
    SYSTEM_TIME_MS.fetch_add(MS_PER_TICK, Relaxed);
    request_resched();
}

fn keyboard_handler(_irq: u32) {
    let mut port: Port<u8> = Port::new(KEYBOARD_PORT);
    let scancode: u8 = unsafe { port.read() };
    let frame = system::ipc::Message::new(
        system::ipc::KERNEL_EVENT_CONN,
        &input_protocol::wire::encode_scancode(scancode),
    );
    kernel::ipc::deliver_to_service(input_protocol::wire::SOURCE_NAME_PS2KEYBOARD, frame);
}

extern "x86-interrupt" fn keyboard_interrupt_handler(_stack_frame: InterruptStackFrame) {
    interrupt::dispatch_irq(InterruptIndex::Keyboard.as_irq());
}

extern "x86-interrupt" fn syscall_handler(_stack_frame: InterruptStackFrame) {
    println!("syscall handler called!");
}
