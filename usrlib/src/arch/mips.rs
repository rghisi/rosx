pub fn raw_syscall(num: usize, arg1: usize, arg2: usize, arg3: usize, arg4: usize) -> usize {
    let result: usize;
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("$2") num => result,
            in("$4") arg1,
            in("$5") arg2,
            in("$6") arg3,
            in("$7") arg4,
        );
    }
    result
}
