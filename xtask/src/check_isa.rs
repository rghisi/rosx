use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::arch::ArchSpec;

#[derive(Debug, PartialEq, Eq)]
pub struct Violation {
    pub mnemonic: String,
    pub occurrences: usize,
}

pub fn audit_disassembly(text: &str) -> Vec<Violation> {
    let mut offenders: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines() {
        let Some((bytes, mnemonic)) = instruction_of(line) else {
            continue;
        };
        if !is_486_safe(bytes, mnemonic) {
            *offenders.entry(mnemonic.to_string()).or_insert(0) += 1;
        }
    }
    offenders
        .into_iter()
        .map(|(mnemonic, occurrences)| Violation { mnemonic, occurrences })
        .collect()
}

fn instruction_of(line: &str) -> Option<(&str, &str)> {
    let mut fields = line.split('\t');
    let address = fields.next()?.trim();
    let digits = address.strip_suffix(':')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = fields.next()?.trim();
    if bytes.is_empty() {
        return None;
    }
    let mut words = fields.next()?.trim().split_whitespace();
    let mut mnemonic = words.next()?;
    while is_instruction_prefix(mnemonic) {
        mnemonic = words.next()?;
    }
    Some((bytes, mnemonic))
}

fn is_instruction_prefix(word: &str) -> bool {
    matches!(
        word,
        "lock" | "rep" | "repe" | "repz" | "repne" | "repnz" | "data16" | "addr16" | "bnd"
    )
}

fn is_486_safe(bytes: &str, mnemonic: &str) -> bool {
    if mnemonic == "tzcnt" {
        return bytes.split_whitespace().next() == Some("f3");
    }
    if mnemonic == "ud2" {
        return matches!(bytes, "0f 0b");
    }
    if (mnemonic.len() == 2 || mnemonic.len() == 3) && mnemonic.starts_with('j') {
        return true;
    }
    if (mnemonic.len() == 4 || mnemonic.len() == 5) && mnemonic.starts_with("set") {
        return true;
    }
    if SIZED_BASES.contains(&mnemonic) || EXACT_486_MNEMONICS.contains(&mnemonic) {
        return true;
    }
    if mnemonic.len() > 1 {
        let (base, suffix) = mnemonic.split_at(mnemonic.len() - 1);
        if matches!(suffix, "b" | "w" | "l") && SIZED_BASES.contains(&base) {
            return true;
        }
    }
    false
}

const SIZED_BASES: &[&str] = &[
    "adc", "add", "and", "btc", "btr", "bts", "bt", "call", "cmp", "dec", "div", "idiv", "imul",
    "inc", "in", "ins", "mul", "neg", "not", "or", "out", "pop", "push", "rcl", "rcr", "rol",
    "ror", "sar", "sbb", "shl", "shr", "shld", "shrd", "sub", "test", "xchg", "xor",
];

const EXACT_486_MNEMONICS: &[&str] = &[
    "aaa", "aad", "aam", "aas", "arpl", "bsf", "bsr", "bswap", "bound", "cbw", "cdq", "cltd",
    "clc", "cld", "cli", "cmc", "cmpxchg", "cwde", "cwtl", "daa", "das", "enter", "hlt",
    "int", "int1", "int3", "into", "iret", "iretd", "lcall", "leave", "lfs", "lgdt", "lgdtl",
    "lgs", "lidt", "lidtl", "ljmp", "lldt", "lmsw", "lret", "lss", "ltr", "lea", "mov", "movb",
    "movl", "movw", "movsb", "movsd", "movsl", "movsw", "movsbl", "movsbw", "movswl", "movzbl",
    "movzwl", "nop", "pause",
    "popa", "popad", "popf", "popfl", "pusha", "pushad", "pushf", "pushfl", "ret", "sahf",
    "scasb", "scasd", "scasl", "scasw", "sgdt", "sgdtl", "sidt", "sidtl", "sldt", "smsw",
    "stosb", "stosd", "stosl", "stosw", "stc", "std", "sti", "str", "verw", "wait", "xadd",
    "xlat", "xlatb", "clts", "invd", "wbinvd", "loop", "loope", "loopz", "loopne", "loopnz",
    "jecxz", "jrcxz", "lodsb", "lodsw", "lodsl", "lodsd", "cmpsb", "cmpsw", "cmpsl", "cmpsd",
];

pub fn run_check_isa(spec: &ArchSpec, user_elfs: &[&str]) -> Result<Vec<String>, String> {
    let objdump = require_objdump()?;
    let mut audited = vec![spec.kernel_elf("release")];
    let release_dir = spec.user_release_dir();
    audited.extend(user_elfs.iter().map(|name| release_dir.join(name)));
    audit_elf_paths(
        &objdump,
        &audited,
        &format!("cargo xtask build {}", spec.name),
    )
}

pub const BOOTLOADER_ELF_NAMES: [&str; 1] = ["fake-kernel-32"];

pub fn run_check_isa_bootloader() -> Result<Vec<String>, String> {
    let objdump = require_objdump()?;
    crate::boot_image::build_fake_kernel();
    crate::boot_image::build_stage2(
        &crate::boot_image::scratch_dir(),
        crate::boot_image::Stage2Flavor::Flat32,
    );
    crate::boot_image::build_stage2(
        &crate::boot_image::scratch_dir(),
        crate::boot_image::Stage2Flavor::Long64,
    );
    let release_dir = crate::workspace_root()
        .join("target")
        .join("rosx-boot-i486")
        .join("release");
    let elfs: Vec<PathBuf> = BOOTLOADER_ELF_NAMES
        .iter()
        .map(|name| release_dir.join(name))
        .collect();
    audit_elf_paths(&objdump, &elfs, "cargo xtask check-isa bootloader")
}

fn require_objdump() -> Result<PathBuf, String> {
    on_path("objdump").ok_or_else(|| {
        "objdump not found on PATH; install binutils (sudo apt install binutils)".to_string()
    })
}

fn audit_elf_paths(
    objdump: &Path,
    elfs: &[PathBuf],
    build_hint: &str,
) -> Result<Vec<String>, String> {
    let mut failures = Vec::new();
    for elf in elfs {
        let output = Command::new(objdump)
            .arg("-d")
            .arg(elf)
            .output()
            .map_err(|err| format!("failed to run objdump on {}: {err}", elf.display()))?;
        if !output.status.success() {
            return Err(format!(
                "objdump failed on {} (missing? run `{}` first)",
                elf.display(),
                build_hint
            ));
        }
        let violations = audit_disassembly(&String::from_utf8_lossy(&output.stdout));
        if !violations.is_empty() {
            let detail = violations
                .iter()
                .map(|v| format!("{} x{}", v.mnemonic, v.occurrences))
                .collect::<Vec<_>>()
                .join(", ");
            failures.push(format!("{}: {detail}", elf.display()));
        }
    }
    Ok(failures)
}

pub fn audit_stage_disassembly(text: &str) -> Vec<Violation> {
    let mut offenders: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines() {
        let Some((_bytes, mnemonic)) = instruction_of(line) else {
            continue;
        };
        if is_post_486(mnemonic) {
            *offenders.entry(mnemonic.to_string()).or_insert(0) += 1;
        }
    }
    offenders
        .into_iter()
        .map(|(mnemonic, occurrences)| Violation { mnemonic, occurrences })
        .collect()
}

fn is_post_486(mnemonic: &str) -> bool {
    mnemonic.starts_with("cmov")
        || matches!(
            mnemonic,
            "cmpxchg8b"
                | "cpuid"
                | "rdtsc"
                | "rdmsr"
                | "wrmsr"
                | "syscall"
                | "sysenter"
                | "sysexit"
                | "fxsave"
                | "fxrstor"
        )
}

pub const LONGMODE_SECTION: &str = ".longmode.text";

pub const LONG_MODE_ALLOW_LIST: [&str; 3] = ["cpuid", "rdmsr", "wrmsr"];

pub fn audit_longmode_disassembly(text: &str) -> Vec<Violation> {
    let mut offenders: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines() {
        let Some((_bytes, mnemonic)) = instruction_of(line) else {
            continue;
        };
        if is_post_486(mnemonic) && !LONG_MODE_ALLOW_LIST.contains(&mnemonic) {
            *offenders.entry(mnemonic.to_string()).or_insert(0) += 1;
        }
    }
    offenders
        .into_iter()
        .map(|(mnemonic, occurrences)| Violation { mnemonic, occurrences })
        .collect()
}

fn count_decoded_instructions(text: &str) -> usize {
    text.lines()
        .filter(|line| instruction_of(line).is_some())
        .count()
}

pub fn audit_stage2_longmode(elf: &Path) -> Result<Vec<String>, String> {
    let objdump = on_path("objdump").ok_or_else(|| {
        "objdump not found on PATH; install binutils (sudo apt install binutils)".to_string()
    })?;
    let plain = disassemble_section(&objdump, elf, ".text", "i386")?;
    let longmode = disassemble_section(&objdump, elf, LONGMODE_SECTION, "i386:x86-64")?;
    if count_decoded_instructions(&longmode) == 0 {
        return Err(format!(
            "no instructions decoded from {LONGMODE_SECTION} in {}; the long-mode code is not \
             landing in its dedicated section",
            elf.display()
        ));
    }
    let mut offenders: Vec<String> = audit_stage_disassembly(&plain)
        .iter()
        .map(|v| format!(".text: {} x{}", v.mnemonic, v.occurrences))
        .collect();
    offenders.extend(
        audit_longmode_disassembly(&longmode)
            .iter()
            .map(|v| format!("{LONGMODE_SECTION}: {} x{}", v.mnemonic, v.occurrences)),
    );
    Ok(offenders)
}

fn disassemble_section(objdump: &Path, elf: &Path, section: &str, machine: &str) -> Result<String, String> {
    let output = Command::new(objdump)
        .args(["-d", "-j", section, "-M", machine])
        .arg(elf)
        .output()
        .map_err(|err| format!("failed to run objdump on {}: {err}", elf.display()))?;
    if !output.status.success() {
        return Err(format!("objdump failed on {}", elf.display()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn audit_stage_binary(path: &Path) -> Result<Vec<String>, String> {
    let objdump = on_path("objdump").ok_or_else(|| {
        "objdump not found on PATH; install binutils (sudo apt install binutils)".to_string()
    })?;
    let output = Command::new(&objdump)
        .args(["-D", "-b", "binary", "-m", "i386"])
        .arg(path)
        .output()
        .map_err(|err| format!("failed to run objdump on {}: {err}", path.display()))?;
    if !output.status.success() {
        return Err(format!("objdump failed on {}", path.display()));
    }
    Ok(audit_stage_disassembly(&String::from_utf8_lossy(&output.stdout))
        .iter()
        .map(|v| format!("{} x{}", v.mnemonic, v.occurrences))
        .collect())
}

pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

pub(crate) fn llvm_tool(name: &str) -> Result<PathBuf, String> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|err| format!("cannot ask rustc for its sysroot to locate {name}: {err}"))?;
    if !sysroot.status.success() {
        return Err(format!("rustc --print sysroot failed while locating {name}"));
    }
    let root = String::from_utf8_lossy(&sysroot.stdout).trim().to_string();
    let rustlib = Path::new(&root).join("lib").join("rustlib");
    let entries =
        std::fs::read_dir(&rustlib).map_err(|err| format!("cannot read {}: {err}", rustlib.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("cannot scan {}: {err}", rustlib.display()))?;
        let candidate = entry.path().join("bin").join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "{name} is not in the rustup toolchain at {root}; install the llvm-tools-preview component"
    ))
}

#[derive(Debug, PartialEq, Eq)]
pub struct LoadDelay {
    pub prev_addr: u64,
    pub cur_addr: u64,
    pub reg: u8,
    pub prev_mnemonic: String,
    pub cur_mnemonic: String,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct MipsAudit {
    pub forbidden: Vec<Violation>,
    pub load_delay: Vec<LoadDelay>,
}

const MIPS1_MNEMONICS: [&str; 69] = [
    "add", "addi", "addiu", "addu", "and", "andi", "div", "divu", "lui", "mult", "multu", "nor",
    "or", "ori", "sll", "sllv", "slt", "slti", "sltu", "sltiu", "sra", "srav", "srl", "srlv",
    "sub", "subu", "xor", "xori", "beq", "bne", "blez", "bgtz", "bltz", "bgez", "bltzal",
    "bgezal", "j", "jal", "jr", "jalr", "lb", "lbu", "lh", "lhu", "lw", "lwl", "lwr", "sb",
    "sh", "sw", "swl", "swr", "mfc0", "mtc0", "mfhi", "mflo", "mthi", "mtlo", "syscall",
    "break", "nop", "move", "not", "neg", "negu", "beqz", "bnez", "b", "bal",
];

const DELAY_PRODUCERS: [&str; 9] = [
    "lw", "lb", "lbu", "lh", "lhu", "lwl", "lwr", "mfc0", "mfc2",
];

const DRET_ENCODING: &str = "10 00 00 42";

enum OperandClass {
    DestFirst,
    Cp0Dest,
    FirstTokenOnly,
    AllSources,
    NoReg,
}

fn operand_class(mnemonic: &str) -> OperandClass {
    match mnemonic {
        "mfc0" | "mfc2" => OperandClass::Cp0Dest,
        "mtc0" | "mtc2" | "mthi" | "mtlo" => OperandClass::FirstTokenOnly,
        "j" | "jal" | "nop" | "syscall" | "break" | "mfhi" | "mflo" => OperandClass::NoReg,
        "sw" | "sb" | "sh" | "swl" | "swr" | "beq" | "bne" | "blez" | "bgtz" | "bltz" | "bgez"
        | "bltzal" | "bgezal" | "beqz" | "bnez" | "jr" | "jalr" | "mult" | "multu" | "div"
        | "divu" => OperandClass::AllSources,
        _ => OperandClass::DestFirst,
    }
}

fn reg_number(token: &str) -> Option<u8> {
    let name = token.strip_prefix('$')?;
    if let Ok(number) = name.parse::<u8>() {
        return Some(number);
    }
    let mapped = match name {
        "zero" => 0,
        "at" => 1,
        "v0" => 2,
        "v1" => 3,
        "a0" => 4,
        "a1" => 5,
        "a2" => 6,
        "a3" => 7,
        "t0" => 8,
        "t1" => 9,
        "t2" => 10,
        "t3" => 11,
        "t4" => 12,
        "t5" => 13,
        "t6" => 14,
        "t7" => 15,
        "s0" => 16,
        "s1" => 17,
        "s2" => 18,
        "s3" => 19,
        "s4" => 20,
        "s5" => 21,
        "s6" => 22,
        "s7" => 23,
        "t8" => 24,
        "t9" => 25,
        "k0" => 26,
        "k1" => 27,
        "gp" => 28,
        "sp" => 29,
        "fp" | "s8" => 30,
        "ra" => 31,
        _ => return None,
    };
    Some(mapped)
}

fn reg_tokens(operands: &str) -> Vec<u8> {
    let mut tokens = Vec::new();
    let bytes = operands.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'$' {
            let mut end = index + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
            {
                end += 1;
            }
            if let Some(number) = reg_number(&operands[index..end]) {
                tokens.push(number);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    tokens
}

fn strip_symbol_annotation(text: &str) -> String {
    match text.find(" <") {
        Some(pos) => text[..pos].trim().to_string(),
        None => text.to_string(),
    }
}

fn label_target_of(line: &str) -> Option<(u64, String)> {
    let line = line.trim();
    let line = line.strip_suffix(':')?;
    let (address, symbol) = line.split_once(' ')?;
    if address.is_empty() || !address.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let symbol = symbol.strip_prefix('<')?.strip_suffix('>')?;
    if symbol.is_empty() {
        return None;
    }
    Some((u64::from_str_radix(address, 16).ok()?, symbol.to_string()))
}

fn symbol_labels(text: &str) -> BTreeMap<String, u64> {
    let mut labels = BTreeMap::new();
    for line in text.lines() {
        if let Some((addr, symbol)) = label_target_of(line) {
            labels.insert(symbol, addr);
        }
    }
    labels
}

fn target_annotation(operands: &str) -> Option<&str> {
    let rest = &operands[operands.find(" <")? + 2..];
    let end = rest.rfind('>')?;
    Some(&rest[..end])
}

fn parse_symbol_annotation(annotation: &str) -> Option<(String, u64)> {
    match annotation.split_once('+') {
        Some((name, addend)) => {
            let digits = addend.strip_prefix("0x").unwrap_or(addend);
            Some((name.to_string(), u64::from_str_radix(digits, 16).ok()?))
        }
        None => Some((annotation.to_string(), 0)),
    }
}

fn mips_instruction_of(line: &str) -> Option<(u64, String, String, String)> {
    let mut fields = line.split('\t');
    let head = fields.next()?.trim();
    let (address, bytes) = head.split_once(':')?;
    let digits = address.trim();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let addr = u64::from_str_radix(digits, 16).ok()?;
    let bytes = bytes.trim();
    if bytes.is_empty() {
        return None;
    }
    let mnemonic = fields.next().map(|field| strip_symbol_annotation(field.trim()));
    let Some(mnemonic) = mnemonic else {
        return None;
    };
    if mnemonic.is_empty() {
        return None;
    }
    let operands = fields.collect::<Vec<_>>().join(" ").trim().to_string();
    Some((addr, bytes.to_string(), mnemonic, operands))
}

fn count_mips_instructions(text: &str) -> usize {
    text.lines()
        .filter(|line| mips_instruction_of(line).is_some())
        .count()
}

fn is_mips1_ok(bytes: &str, mnemonic: &str, allow_llsc: bool) -> bool {
    if mnemonic == "<unknown>" {
        return bytes == DRET_ENCODING;
    }
    if mnemonic == "dret" {
        return true;
    }
    if (mnemonic == "ll" || mnemonic == "sc") && allow_llsc {
        return true;
    }
    MIPS1_MNEMONICS.contains(&mnemonic)
}

fn reads_register(mnemonic: &str, tokens: &[u8], reg: u8) -> bool {
    match operand_class(mnemonic) {
        OperandClass::DestFirst => tokens.get(1..).is_some_and(|rest| rest.contains(&reg)),
        OperandClass::Cp0Dest => false,
        OperandClass::FirstTokenOnly => tokens.first() == Some(&reg),
        OperandClass::AllSources => tokens.contains(&reg),
        OperandClass::NoReg => false,
    }
}

fn lwl_lwr_pair(prev: &str, cur: &str, prev_tokens: &[u8], cur_tokens: &[u8]) -> bool {
    let unaligned = |mnemonic: &str| mnemonic == "lwl" || mnemonic == "lwr";
    unaligned(prev)
        && unaligned(cur)
        && prev_tokens.first() == cur_tokens.first()
}

fn load_delay_between(
    prev_addr: u64,
    prev_mnemonic: &str,
    prev_tokens: &[u8],
    cur_addr: u64,
    cur_mnemonic: &str,
    cur_tokens: &[u8],
) -> Option<LoadDelay> {
    if !DELAY_PRODUCERS.contains(&prev_mnemonic) {
        return None;
    }
    let reg = *prev_tokens.first()?;
    if lwl_lwr_pair(prev_mnemonic, cur_mnemonic, prev_tokens, cur_tokens) {
        return None;
    }
    reads_register(cur_mnemonic, cur_tokens, reg).then(|| LoadDelay {
        prev_addr,
        cur_addr,
        reg,
        prev_mnemonic: prev_mnemonic.to_string(),
        cur_mnemonic: cur_mnemonic.to_string(),
    })
}

fn branch_target(
    mnemonic: &str,
    operands: &str,
    labels: &BTreeMap<String, u64>,
) -> Option<u64> {
    if !matches!(
        mnemonic,
        "b" | "bal" | "beq" | "bne" | "beqz" | "bnez" | "blez" | "bgtz" | "bltz" | "bgez"
            | "bltzal" | "bgezal" | "j" | "jal"
    ) {
        return None;
    }
    if let Some((name, addend)) = target_annotation(operands).and_then(parse_symbol_annotation)
        && let Some(&addr) = labels.get(&name)
    {
        return Some(addr + addend);
    }
    let last = strip_symbol_annotation(operands);
    let last = last.rsplit(',').next()?.trim();
    let digits = last.strip_prefix("0x").unwrap_or(last);
    u64::from_str_radix(digits, 16).ok()
}

pub fn audit_mips1_disassembly(text: &str, allow_llsc: bool) -> MipsAudit {
    let labels = symbol_labels(text);
    let mut forbidden: BTreeMap<String, usize> = BTreeMap::new();
    let mut load_delay = Vec::new();
    let mut prev: Option<(u64, String, Vec<u8>)> = None;
    let mut instructions: Vec<(u64, String, Vec<u8>, Option<u64>)> = Vec::new();
    for line in text.lines() {
        if line.starts_with("Disassembly of section ") {
            prev = None;
            continue;
        }
        let Some((addr, bytes, mnemonic, operands)) = mips_instruction_of(line) else {
            continue;
        };
        if !is_mips1_ok(&bytes, &mnemonic, allow_llsc) {
            *forbidden.entry(mnemonic.clone()).or_insert(0) += 1;
        }
        let tokens = reg_tokens(&strip_symbol_annotation(&operands));
        if let Some((prev_addr, prev_mnemonic, prev_tokens)) = prev.as_ref()
            && *prev_addr + 4 == addr
            && let Some(hazard) = load_delay_between(
                *prev_addr,
                prev_mnemonic,
                prev_tokens,
                addr,
                &mnemonic,
                &tokens,
            )
        {
            load_delay.push(hazard);
        }
        prev = Some((addr, mnemonic.clone(), tokens.clone()));
        let target = branch_target(&mnemonic, &operands, &labels);
        instructions.push((addr, mnemonic, tokens, target));
    }
    let mut by_addr: BTreeMap<u64, usize> = BTreeMap::new();
    for (index, (addr, _, _, _)) in instructions.iter().enumerate() {
        by_addr.insert(*addr, index);
    }
    for (index, (addr, _, _, target)) in instructions.iter().enumerate() {
        let Some(target) = target else { continue };
        let Some((delay_addr, delay_mnemonic, delay_tokens, _)) = instructions.get(index + 1)
        else {
            continue;
        };
        if *delay_addr != addr + 4 {
            continue;
        }
        let Some(&target_index) = by_addr.get(target) else {
            continue;
        };
        let (target_addr, target_mnemonic, target_tokens, _) = &instructions[target_index];
        if *target_addr == delay_addr + 4 {
            continue;
        }
        if let Some(hazard) = load_delay_between(
            *delay_addr,
            delay_mnemonic,
            delay_tokens,
            *target_addr,
            target_mnemonic,
            target_tokens,
        ) {
            load_delay.push(hazard);
        }
    }
    MipsAudit {
        forbidden: forbidden
            .into_iter()
            .map(|(mnemonic, occurrences)| Violation { mnemonic, occurrences })
            .collect(),
        load_delay,
    }
}

pub fn run_check_isa_mips(spec: &ArchSpec, user_elfs: &[&str]) -> Result<Vec<String>, String> {
    let objdump = llvm_tool("llvm-objdump")?;
    let kernel_elf = spec.kernel_elf("release");
    let mut audited = vec![(kernel_elf.clone(), true)];
    let release_dir = spec.user_release_dir();
    audited.extend(
        user_elfs
            .iter()
            .map(|name| (release_dir.join(name), false)),
    );
    let mut failures = Vec::new();
    for (elf, is_kernel) in &audited {
        let output = Command::new(&objdump)
            .args(["-d", "-z"])
            .arg(elf)
            .output()
            .map_err(|err| {
                format!(
                    "failed to run {} on {}: {err}",
                    objdump.display(),
                    elf.display()
                )
            })?;
        if !output.status.success() {
            return Err(format!(
                "llvm-objdump failed on {} (missing? run `cargo xtask build {}` first)",
                elf.display(),
                spec.name
            ));
        }
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if count_mips_instructions(&text) == 0 {
            return Err(format!(
                "llvm-objdump decoded no instructions from {}; the MIPS audit would pass vacuously",
                elf.display()
            ));
        }
        let audit = audit_mips1_disassembly(&text, !is_kernel);
        if audit.forbidden.is_empty() && audit.load_delay.is_empty() {
            continue;
        }
        let mut detail = Vec::new();
        if !audit.forbidden.is_empty() {
            let mnemonics = audit
                .forbidden
                .iter()
                .map(|v| format!("{} x{}", v.mnemonic, v.occurrences))
                .collect::<Vec<_>>()
                .join(", ");
            detail.push(format!("non-MIPS-I mnemonics: {mnemonics}"));
        }
        if !audit.load_delay.is_empty() {
            let hazards = audit
                .load_delay
                .iter()
                .map(|h| {
                    format!(
                        "{} at {:#x} feeds {} at {:#x} reading ${}",
                        h.prev_mnemonic, h.prev_addr, h.cur_mnemonic, h.cur_addr, h.reg
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            detail.push(format!("load-delay hazards: {hazards}"));
        }
        failures.push(format!("{}: {}", elf.display(), detail.join("; ")));
    }
    Ok(failures)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn objdump_line(bytes: &str, text: &str) -> String {
        format!("  1010ab:\t{bytes:<20}\t{text}")
    }

    fn audit(lines: &[String]) -> Vec<Violation> {
        audit_disassembly(&lines.join("\n"))
    }

    #[test]
    fn header_and_padding_lines_are_not_instructions() {
        let lines = vec![
            String::from(""),
            String::from("/build/rosx-x86_32:     file format elf32-i386"),
            String::from("Disassembly of section .text:"),
            String::from("00101000 <_start>:"),
            objdump_line("90", ""),
        ];
        assert_eq!(audit(&lines), vec![]);
    }

    #[test]
    fn pentium_and_later_mnemonics_are_violations() {
        for mnemonic in ["cmovne", "cmova", "cmpxchg8b", "cpuid", "rdtsc", "rdmsr", "wrmsr"] {
            let found = audit(&[objdump_line("0f 44 c1", &format!("{mnemonic}   %ecx,%eax"))]);
            assert_eq!(found.len(), 1, "{mnemonic} must be rejected");
            assert_eq!(found[0].mnemonic, mnemonic);
        }
    }

    #[test]
    fn fpu_sse_mmxt_and_guard_mnemonics_are_violations() {
        for mnemonic in [
            "fxsave", "fxrstor", "fld", "fmul", "fadd", "movaps", "movss", "addps", "movq",
            "paddw", "pcmpeqb", "syscall", "sysenter", "lfence", "mfence", "rdpmc", "rdshr",
        ] {
            let found = audit(&[objdump_line("0f ae 00", &format!("{mnemonic}   (%eax)"))]);
            assert_eq!(found.len(), 1, "{mnemonic} must be rejected");
        }
    }

    #[test]
    fn kernel_workhorse_mnemonics_are_486_safe() {
        let lines = [
            ("55", "push   %ebp"),
            ("89 e5", "mov    %esp,%ebp"),
            ("f0 0f b1 08", "lock cmpxchg %ecx,(%eax)"),
            ("f0 0f c1 0f", "lock xadd %ecx,(%edi)"),
            ("f0 ff 0f", "lock decl (%edi)"),
            ("f0 83 83 98 05 01 00 0a", "lock addl $0xa,0x10598(%ebx)"),
            ("f3 0f bc c9", "tzcnt  %ecx,%ecx"),
            ("0f bc c9", "bsf    %ecx,%ecx"),
            ("f3 90", "pause"),
            ("90", "nop"),
            ("0f b6 c0", "movzbl %al,%eax"),
            ("0f a4 d0 05", "shld   $0x5,%edx,%eax"),
            ("f3 a5", "rep movsl %ds:(%esi),%es:(%edi)"),
            ("0f b1 08", "cmpxchg %ecx,(%eax)"),
            ("cd 80", "int    $0x80"),
            ("cf", "iret"),
            ("0f 01 1d 00 10 00 00", "lgdtl  0x1000"),
            ("9c", "pushf"),
            ("f7 e1", "mull   %ecx"),
            ("0f ac d0 03", "shrd   $0x3,%edx,%eax"),
            ("0f ba 38 01", "btsl   $0x1,(%eax)"),
            ("8d 45 f4", "lea    0xfffffff4(%ebp),%eax"),
            ("e8 00 00 00 00", "call   1010b0 <foo>"),
            ("74 05", "je     1010b2 <bar>"),
            ("0f 9e c0", "setg   %al"),
            ("66 89 10", "movw   %dx,(%eax)"),
            ("ec", "in     $0x21,%al"),
            ("e6 21", "out    %al,$0x21"),
            ("99", "cltd"),
        ];
        let lines: Vec<String> = lines.iter().map(|(b, t)| objdump_line(b, t)).collect();
        assert_eq!(audit(&lines), vec![]);
    }

    #[test]
    fn tzcnt_without_legacy_prefix_is_a_violation() {
        let found = audit(&[objdump_line("0f bc c9", "tzcnt  %ecx,%ecx")]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].mnemonic, "tzcnt");
    }

    #[test]
    fn reserved_opcode_trap_encoding_is_486_safe() {
        let found = audit(&[objdump_line("0f 0b", "ud2")]);
        assert_eq!(found, vec![]);
    }

    #[test]
    fn ud2_with_any_extra_byte_is_a_violation() {
        for bytes in ["f3 0f 0b", "66 0f 0b", "0f 0b 0f 0b"] {
            let found = audit(&[objdump_line(bytes, "ud2")]);
            assert_eq!(found.len(), 1, "{bytes} must be rejected");
            assert_eq!(found[0].mnemonic, "ud2");
        }
    }

    #[test]
    fn lzcnt_is_a_violation_even_with_prefix() {
        let found = audit(&[objdump_line("f3 0f bd c9", "lzcnt  %ecx,%ecx")]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].mnemonic, "lzcnt");
    }

    #[test]
    fn occurrence_counts_aggregate_per_mnemonic() {
        let lines = vec![
            objdump_line("0f 44 c1", "cmovne %ecx,%eax"),
            objdump_line("0f 44 d0", "cmovne %edx,%eax"),
            objdump_line("0f a2", "cpuid"),
        ];
        let found = audit(&lines);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].mnemonic, "cmovne");
        assert_eq!(found[0].occurrences, 2);
        assert_eq!(found[1].mnemonic, "cpuid");
        assert_eq!(found[1].occurrences, 1);
    }

    #[test]
    fn prefix_stripped_lock_and_rep_forms_pass_through_to_base_checks() {
        let bad = audit(&[objdump_line("f0 0f c7 08", "lock cmpxchg8b (%eax)")]);
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].mnemonic, "cmpxchg8b");
        let rep_cmov = audit(&[objdump_line("f3 0f 44 c1", "rep cmovne %ecx,%eax")]);
        assert_eq!(rep_cmov[0].mnemonic, "cmovne");
    }

    fn stage_lines(entries: &[(&str, &str)]) -> String {
        entries
            .iter()
            .map(|(b, t)| objdump_line(b, t))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn stage_audit_flags_only_post_486_mnemonics() {
        let clean = stage_lines(&[
            ("eb 3f", "jmp    42 <.L1>"),
            ("89 e5", "mov    %esp,%ebp"),
            ("f3 a5", "rep movsl %ds:(%esi),%es:(%edi)"),
            ("cd 80", "int    $0x80"),
            ("cf", "iret"),
            ("0f b6 c0", "movzbl %al,%eax"),
            ("66 89 10", "movw   %dx,(%eax)"),
        ]);
        assert_eq!(audit_stage_disassembly(&clean), vec![]);

        let dirty = stage_lines(&[
            ("0f 44 c1", "cmovne %ecx,%eax"),
            ("0f 44 d0", "cmovne %edx,%eax"),
            ("0f c7 08", "cmpxchg8b (%eax)"),
            ("0f a2", "cpuid"),
            ("31 c0", "xor    %eax,%eax"),
        ]);
        let found = audit_stage_disassembly(&dirty);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].mnemonic, "cmovne");
        assert_eq!(found[0].occurrences, 2);
        assert_eq!(found[1].mnemonic, "cmpxchg8b");
        assert_eq!(found[2].mnemonic, "cpuid");
    }

    #[test]
    fn stage_audit_tolerates_garbage_decode_of_data_regions() {
        let fpu_and_386_noise = stage_lines(&[
            ("d9 c0", "fld    %st(0),%st"),
            ("de c1", "fmulp  %st,%st(1)"),
            ("66 0f 6f c1", "pavgb  %xmm1,%xmm0"),
            ("df f8", "fnstsw %ax"),
            ("0f 0f c1 00", "nm    %ecx"),
        ]);
        assert_eq!(audit_stage_disassembly(&fpu_and_386_noise), vec![]);
    }

    #[test]
    fn stage_audit_flags_sysenter_rdtsc_and_fxsave_families() {
        for mnemonic in [
            "sysenter",
            "sysexit",
            "rdtsc",
            "rdmsr",
            "wrmsr",
            "fxsave",
            "fxrstor",
            "cmpxchg8b",
            "cpuid",
        ] {
            let line = stage_lines(&[("0f 34", mnemonic)]);
            let found = audit_stage_disassembly(&line);
            assert_eq!(found.len(), 1, "{mnemonic} must be rejected");
        }
    }

    #[test]
    fn longmode_audit_admits_exactly_the_guard_and_msr_mnemonics() {
        let admitted = stage_lines(&[
            ("0f a2", "cpuid"),
            ("0f 32", "rdmsr"),
            ("0f 30", "wrmsr"),
            ("48 c7 c4 00 f0 07 00", "movabs $0x7f000,%rsp"),
            ("cb", "lret"),
        ]);
        assert_eq!(audit_longmode_disassembly(&admitted), vec![]);

        let rejected = stage_lines(&[
            ("0f 05", "syscall"),
            ("0f 44 c1", "cmovne %ecx,%eax"),
            ("0f 31", "rdtsc"),
        ]);
        let found = audit_longmode_disassembly(&rejected);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].mnemonic, "cmovne");
        assert_eq!(found[1].mnemonic, "rdtsc");
        assert_eq!(found[2].mnemonic, "syscall");
    }

    #[test]
    fn an_empty_disassembly_decodes_no_instructions() {
        let header_only = "Disassembly of section .longmode.text:\n\n000118d0 <switch>:\n";
        assert_eq!(count_decoded_instructions(header_only), 0);
        let with_code = stage_lines(&[("0f a2", "cpuid"), ("c3", "ret")]);
        assert_eq!(count_decoded_instructions(&with_code), 2);
    }

    fn mips_line(addr: u64, bytes: &str, text: &str) -> String {
        format!("{addr:08x}: {bytes}\t{text}")
    }

    fn mips_instr(addr: u64, text: &str) -> String {
        mips_line(addr, "00 00 00 00", text)
    }

    fn audit_mips(lines: &[String], allow_llsc: bool) -> MipsAudit {
        audit_mips1_disassembly(&lines.join("\n"), allow_llsc)
    }

    #[test]
    fn the_assessment_miscompile_sequence_is_a_load_delay_violation() {
        let lines = vec![
            mips_instr(0x8001_0000, "beqz\t$1, 0x80010044 <unpadded>"),
            mips_instr(0x8001_0004, "lw\t$2, 0x0($4)"),
            mips_instr(0x8001_0008, "sltiu\t$1, $2, 0x80"),
        ];
        let audit = audit_mips(&lines, false);
        assert!(audit.forbidden.is_empty());
        assert_eq!(
            audit.load_delay,
            vec![LoadDelay {
                prev_addr: 0x8001_0004,
                cur_addr: 0x8001_0008,
                reg: 2,
                prev_mnemonic: "lw".to_string(),
                cur_mnemonic: "sltiu".to_string(),
            }]
        );
    }

    #[test]
    fn a_nop_between_load_and_use_is_clean() {
        let lines = vec![
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            mips_instr(0x8001_0004, "nop"),
            mips_instr(0x8001_0008, "sltiu\t$1, $2, 0x80"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
    }

    #[test]
    fn stores_and_branches_read_their_register_operands() {
        let store = vec![
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            mips_instr(0x8001_0004, "sw\t$3, 0x0($2)"),
        ];
        assert_eq!(audit_mips(&store, false).load_delay.len(), 1);
        let branch = vec![
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            mips_instr(0x8001_0004, "beq\t$2, $3, 0x80010044"),
        ];
        assert_eq!(audit_mips(&branch, false).load_delay.len(), 1);
        let jump = vec![
            mips_instr(0x8001_0000, "lw\t$31, 0x0($4)"),
            mips_instr(0x8001_0004, "jalr\t$31"),
        ];
        assert_eq!(audit_mips(&jump, false).load_delay.len(), 1);
    }

    #[test]
    fn register_names_and_numbers_are_the_same_register() {
        let lines = vec![
            mips_instr(0x8001_0000, "lw\t$v0, 0x0($a0)"),
            mips_instr(0x8001_0004, "addiu\t$sp, $v0, 0x4"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay.len(), 1);
        let mixed = vec![
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            mips_instr(0x8001_0004, "addu\t$3, $4, $v0"),
        ];
        assert_eq!(audit_mips(&mixed, false).load_delay.len(), 1);
    }

    #[test]
    fn the_unaligned_load_pair_is_legal() {
        let lines = vec![
            mips_instr(0x8001_0000, "lwl\t$2, 0x1($4)"),
            mips_instr(0x8001_0004, "lwr\t$2, 0x0($4)"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
        let unpaired = vec![
            mips_instr(0x8001_0000, "lwl\t$2, 0x1($4)"),
            mips_instr(0x8001_0004, "lw\t$3, 0x0($2)"),
        ];
        assert_eq!(audit_mips(&unpaired, false).load_delay.len(), 1);
    }

    #[test]
    fn coprocessor_operands_are_not_general_purpose_registers() {
        let lines = vec![
            mips_instr(0x8001_0000, "lw\t$12, 0x0($4)"),
            mips_instr(0x8001_0004, "mtc0\t$3, $12, 0x0"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
        let cp0_number_is_never_a_flag = vec![
            mips_instr(0x8001_0000, "mfc0\t$2, $12, 0x0"),
            mips_instr(0x8001_0004, "mtc0\t$3, $12, 0x0"),
        ];
        assert_eq!(audit_mips(&cp0_number_is_never_a_flag, false).load_delay, vec![]);
        let mtc0_reads_its_first_operand = vec![
            mips_instr(0x8001_0000, "lw\t$3, 0x0($4)"),
            mips_instr(0x8001_0004, "mtc0\t$3, $12, 0x0"),
        ];
        assert_eq!(audit_mips(&mtc0_reads_its_first_operand, false).load_delay.len(), 1);
    }

    #[test]
    fn hi_lo_is_not_a_producer_and_not_checked() {
        let lines = vec![
            mips_instr(0x8001_0000, "multu\t$2, $3"),
            mips_instr(0x8001_0004, "mfhi\t$4"),
            mips_instr(0x8001_0008, "addu\t$5, $4, $6"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
    }

    #[test]
    fn post_mips_i_mnemonics_are_forbidden() {
        for mnemonic in ["movn", "movz", "madd", "mul", "clz", "sync", "ext", "eret"] {
            let lines = vec![mips_instr(0x8001_0000, &format!("{mnemonic}\t$2, $3"))];
            let audit = audit_mips(&lines, true);
            assert_eq!(audit.forbidden.len(), 1, "{mnemonic} must be rejected");
            assert_eq!(audit.forbidden[0].mnemonic, mnemonic);
        }
    }

    #[test]
    fn ll_sc_are_refused_in_the_kernel_and_allowed_in_user() {
        let lines = vec![
            mips_instr(0x8001_0000, "ll\t$2, 0x0($4)"),
            mips_instr(0x8001_0004, "sc\t$3, 0x0($4)"),
        ];
        let kernel = audit_mips(&lines, false);
        assert_eq!(kernel.forbidden.len(), 2);
        assert_eq!(kernel.load_delay, vec![]);
        let user = audit_mips(&lines, true);
        assert!(user.forbidden.is_empty());
    }

    #[test]
    fn the_dret_word_encoding_is_admitted_and_other_unknowns_are_not() {
        let dret = vec![mips_line(0x8001_0000, "10 00 00 42", "<unknown>")];
        assert!(audit_mips(&dret, false).forbidden.is_empty());
        let dret_named = vec![mips_instr(0x8001_0000, "dret")];
        assert!(audit_mips(&dret_named, false).forbidden.is_empty());
        let other = vec![mips_line(0x8001_0000, "11 00 00 42", "<unknown>")];
        assert_eq!(audit_mips(&other, false).forbidden.len(), 1);
    }

    #[test]
    fn symbol_annotations_do_not_leak_into_mnemonics_or_operands() {
        let lines = vec![
            mips_line(0x1c, "00 00 00 00", "nop <main>"),
            mips_line(0x20, "01 00 02 24", "addiu\t$2, $zero, 0x1 <main+0x1>"),
            mips_line(0x24, "21 00 00 10", "b\t0x290 <sym+0x1a4>"),
            mips_line(0x28, "b5 02 11 04", "bal\t0xcd8 <sym>"),
            mips_line(0x2c, "00 00 00 0c", "syscall <main>"),
        ];
        let audit = audit_mips(&lines, false);
        assert!(audit.forbidden.is_empty());
        assert!(audit.load_delay.is_empty());
        let hazard = vec![
            mips_line(0x30, "02 00 02 8c", "lw\t$2, 0x0($4) <main+0x30>"),
            mips_line(0x34, "01 00 42 00", "addu\t$1, $2, $2 <main+0x34>"),
        ];
        assert_eq!(audit_mips(&hazard, false).load_delay.len(), 1);
    }

    #[test]
    fn section_changes_break_the_pairing() {
        let lines = vec![
            String::from("Disassembly of section .text.init:"),
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            String::from("Disassembly of section .text:"),
            mips_instr(0x8001_0004, "addu\t$3, $2, $5"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
    }

    #[test]
    fn symbol_and_header_lines_do_not_break_the_pairing() {
        let lines = vec![
            String::from("/build/psx: file format elf32-mips"),
            String::from("Disassembly of section .text:"),
            String::from("80010000 <_start>:"),
            mips_instr(0x8001_0000, "lw\t$2, 0x0($4)"),
            String::from("80010004 <kernel_main>:"),
            mips_instr(0x8001_0004, "addu\t$3, $2, $5"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay.len(), 1);
    }

    #[test]
    fn a_load_in_a_delay_slot_that_feeds_the_branch_target_is_a_violation() {
        let lines = vec![
            mips_instr(0x8001_0000, "beq\t$4, $5, 0x80010010"),
            mips_instr(0x8001_0004, "lw\t$2, 0x0($6)"),
            mips_instr(0x8001_0008, "nop"),
            mips_instr(0x8001_000c, "nop"),
            mips_instr(0x8001_0010, "addu\t$3, $2, $7"),
        ];
        let audit = audit_mips(&lines, false);
        assert!(audit.forbidden.is_empty());
        assert_eq!(
            audit.load_delay,
            vec![LoadDelay {
                prev_addr: 0x8001_0004,
                cur_addr: 0x8001_0010,
                reg: 2,
                prev_mnemonic: "lw".to_string(),
                cur_mnemonic: "addu".to_string(),
            }]
        );
    }

    #[test]
    fn a_load_in_a_delay_slot_whose_target_does_not_read_it_is_clean() {
        let lines = vec![
            mips_instr(0x8001_0000, "beq\t$4, $5, 0x80010010"),
            mips_instr(0x8001_0004, "lw\t$2, 0x0($6)"),
            mips_instr(0x8001_0008, "nop"),
            mips_instr(0x8001_000c, "nop"),
            mips_instr(0x8001_0010, "addu\t$3, $7, $8"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
    }

    #[test]
    fn a_call_delay_slot_feeding_the_callee_entry_is_a_violation() {
        let lines = vec![
            String::from("Disassembly of section .text:"),
            mips_line(0x8001_0044, "f3 45 00 0c", "jal\t0x117cc <kernel_main>"),
            mips_instr(0x8001_0048, "lw\t$2, 0x0($6)"),
            mips_instr(0x8001_004c, "nop"),
            mips_instr(0x8001_0050, "nop"),
            String::from("800117cc <kernel_main>:"),
            mips_instr(0x8001_17cc, "sw\t$2, 0x0($8)"),
        ];
        let audit = audit_mips(&lines, false);
        assert_eq!(audit.load_delay.len(), 1);
        assert_eq!(audit.load_delay[0].prev_addr, 0x8001_0048);
        assert_eq!(audit.load_delay[0].cur_addr, 0x8001_17cc);
    }

    #[test]
    fn a_jump_with_a_symbol_offset_annotation_is_resolved_through_the_label() {
        let lines = vec![
            String::from("Disassembly of section .text:"),
            String::from("80010000 <_start>:"),
            mips_instr(0x8001_0020, "sw\t$2, 0x0($8)"),
            mips_line(0x8001_0038, "08 40 00 08", "j\t0x10020 <_start+0x20>"),
            mips_instr(0x8001_003c, "lw\t$2, 0x0($6)"),
        ];
        let audit = audit_mips(&lines, false);
        assert_eq!(audit.load_delay.len(), 1);
        assert_eq!(audit.load_delay[0].prev_addr, 0x8001_003c);
        assert_eq!(audit.load_delay[0].cur_addr, 0x8001_0020);
    }

    #[test]
    fn a_target_that_is_the_fall_through_is_reported_once() {
        let lines = vec![
            mips_instr(0x8001_0000, "beq\t$4, $5, 0x80010008"),
            mips_instr(0x8001_0004, "lw\t$2, 0x0($6)"),
            mips_instr(0x8001_0008, "addu\t$3, $2, $7"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay.len(), 1);
    }

    #[test]
    fn an_unresolved_target_or_a_register_target_is_not_followed() {
        let lines = vec![
            mips_instr(0x8001_0000, "j\t0x90000000"),
            mips_instr(0x8001_0004, "lw\t$2, 0x0($6)"),
            mips_instr(0x8001_0008, "nop"),
            mips_instr(0x8001_000c, "jr\t$31"),
            mips_instr(0x8001_0010, "nop"),
        ];
        assert_eq!(audit_mips(&lines, false).load_delay, vec![]);
    }
}
