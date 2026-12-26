//! `cfg(merge_all)`: the engine beside this harness can merge all its runs.
//! The same harness is also built against earlier versions, which cannot.
fn main() {
    let source = "../../src/engine/merge_all.rs";
    println!("cargo::rustc-check-cfg=cfg(merge_all)");
    println!("cargo::rerun-if-changed={source}");
    if std::path::Path::new(source).exists() {
        println!("cargo::rustc-cfg=merge_all");
    }
}
