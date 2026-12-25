pub const EXTENSION_CONSOLE: usize = 0x01;
pub const EXTENSION_SET_TIMER: usize = 0x5449_4D45;
pub const EXTENSION_SRST: usize = 0x5352_5354;

pub const FUNCTION_CONSOLE_PUTCHAR: usize = 0;
pub const FUNCTION_SET_TIMER: usize = 0;
pub const FUNCTION_SRST_SHUTDOWN: usize = 0;

pub const SBI_SUCCESS: i32 = 0;
pub const SBI_ERR_FAILED: i32 = -1;
pub const SBI_ERR_NOT_SUPPORTED: i32 = -2;
pub const SBI_ERR_INVALID_PARAM: i32 = -3;
pub const SBI_ERR_INVALID_ADDRESS: i32 = -4;
pub const SBI_ERR_DENIED: i32 = -5;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SbiError {
    Failed,
    NotSupported,
    InvalidParam,
    InvalidAddress,
    Denied,
    Unknown,
}

pub const fn decode_error(code: i32) -> Option<SbiError> {
    match code {
        SBI_SUCCESS => None,
        SBI_ERR_FAILED => Some(SbiError::Failed),
        SBI_ERR_NOT_SUPPORTED => Some(SbiError::NotSupported),
        SBI_ERR_INVALID_PARAM => Some(SbiError::InvalidParam),
        SBI_ERR_INVALID_ADDRESS => Some(SbiError::InvalidAddress),
        SBI_ERR_DENIED => Some(SbiError::Denied),
        _ => Some(SbiError::Unknown),
    }
}

/// One SBI ecall: `a7` carries the extension, `a6` the function, `a0..a1` the
/// arguments; the firmware answers with an error in `a0` and a value in `a1`.
/// The register contract is the SBI call ABI, not Rust's. See
/// docs/rationale/riscv-machine-seams.md.
#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
fn ecall(extension: usize, function: usize, arg0: usize, arg1: usize) -> (i32, usize) {
    let error: usize;
    let value: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") arg0 => error,
            inlateout("a1") arg1 => value,
            in("a6") function,
            in("a7") extension,
        );
    }
    (error as i32, value)
}

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub fn console_putchar(character: u8) -> Result<(), SbiError> {
    let (code, _) = ecall(EXTENSION_CONSOLE, FUNCTION_CONSOLE_PUTCHAR, character as usize, 0);
    decode_error(code).map_or(Ok(()), Err)
}

#[cfg(target_arch = "riscv64")]
pub fn set_timer(stime_value: u64) -> Result<(), SbiError> {
    let (code, _) = ecall(EXTENSION_SET_TIMER, FUNCTION_SET_TIMER, stime_value as usize, 0);
    decode_error(code).map_or(Ok(()), Err)
}

#[cfg(target_arch = "riscv32")]
pub fn set_timer(stime_value: u64) -> Result<(), SbiError> {
    let (code, _) = ecall(
        EXTENSION_SET_TIMER,
        FUNCTION_SET_TIMER,
        stime_value as u32 as usize,
        (stime_value >> 32) as usize,
    );
    decode_error(code).map_or(Ok(()), Err)
}

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub fn shutdown() -> Result<(), SbiError> {
    let (code, _) = ecall(EXTENSION_SRST, FUNCTION_SRST_SHUTDOWN, 0, 0);
    decode_error(code).map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_error_maps_every_firmware_code() {
        assert_eq!(decode_error(SBI_SUCCESS), None);
        assert_eq!(decode_error(SBI_ERR_FAILED), Some(SbiError::Failed));
        assert_eq!(decode_error(SBI_ERR_NOT_SUPPORTED), Some(SbiError::NotSupported));
        assert_eq!(decode_error(SBI_ERR_INVALID_PARAM), Some(SbiError::InvalidParam));
        assert_eq!(decode_error(SBI_ERR_INVALID_ADDRESS), Some(SbiError::InvalidAddress));
        assert_eq!(decode_error(SBI_ERR_DENIED), Some(SbiError::Denied));
        assert_eq!(decode_error(-99), Some(SbiError::Unknown));
        assert_eq!(decode_error(1), Some(SbiError::Unknown));
    }
}
