pub fn raw_syscall(num: usize, arg1: usize, arg2: usize, arg3: usize) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!(
            ".option push",
            ".option norvc",
            "ebreak",
            ".option pop",
            inlateout("a0") arg1 => result,
            in("a1") arg2,
            in("a2") arg3,
            in("a7") num,
        );
    }
    result
}
