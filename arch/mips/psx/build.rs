fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("mips") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo::rustc-link-arg=-T{dir}/linker.ld");
    }
}
