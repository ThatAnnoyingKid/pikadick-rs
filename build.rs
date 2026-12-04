fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("Missing CARGO_CFG_TARGET_OS");

    if target_os == "linux" && cfg!(feature = "debian") {
        println!("cargo::rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib/pikadick");
    }
}
