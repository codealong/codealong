// Cargo reads a package's build dependencies only when it has a build script, and this crate's
// are half of what it's for (Cargo.toml). It has nothing to do, and nothing to do again.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
