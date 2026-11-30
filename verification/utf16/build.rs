#[cfg(feature = "lean-verification")]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(lean_verification)");
    println!("cargo:rustc-cfg=lean_verification");
    lean_rust_build::Builder::new().compile().unwrap();
}

#[cfg(not(feature = "lean-verification"))]
fn main() {}
