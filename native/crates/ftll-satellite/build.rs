//! Only the release bundler supplies CLIProxy. Ordinary builds stay offline.

fn main() {
    println!("cargo:rerun-if-env-changed=FTLL_BUNDLE_CLIPROXY");
    println!("cargo:rustc-check-cfg=cfg(bundled_cliproxy)");
    if let Some(path) = std::env::var_os("FTLL_BUNDLE_CLIPROXY") {
        let path = std::fs::canonicalize(path).expect("CLIProxy executable for the bundle");
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-env=FTLL_CLIPROXY_PATH={}", path.display());
        println!("cargo:rustc-cfg=bundled_cliproxy");
    }
}
