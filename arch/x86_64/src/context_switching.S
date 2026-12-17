.global swap_context

swap_context: # Parameters: RDI = *mut usize (where to store SP), RSI = usize (SP to load)
    cli
    test rdi, rdi
    jz skip_save
    push r15
    push r14
    push r13
    push r12
    push r11
    push r10
    push r9
    push r8
    push rdi
    push rsi
    push rbp
    push rdx
    push rcx
    push rbx
    push rax
    mov [rdi], rsp      # Save current SP (RSP points to complete 144-byte frame)
skip_save:
    mov rsp, rsi        # Load new SP (points to target's interrupt frame)
    pop rax
    pop rbx
    pop rcx
    pop rdx
    pop rbp
    pop rsi
    pop rdi
    pop r8
    pop r9
    pop r10
    pop r11
    pop r12
    pop r13
    pop r14
    pop r15
    ret      # Jump to task's RIP; IF stays cleared, syscall.S restores it at the user boundary
