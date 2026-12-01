// ONNX Runtime is a static C++ library. Platform glue it needs but rustc does not add by itself:
//  * macOS: its CoreML objects call ___isPlatformVersionAtLeast (clang's runtime library).
//  * Linux: libstdc++ must come *after* the ONNX objects on the link line, or the C++ symbols are dropped.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-lstdc++");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        if let Ok(out) = std::process::Command::new("clang").arg("--print-resource-dir").output() {
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let lib = format!("{dir}/lib/darwin");
            if std::path::Path::new(&format!("{lib}/libclang_rt.osx.a")).exists() {
                println!("cargo:rustc-link-search=native={lib}");
                println!("cargo:rustc-link-lib=static=clang_rt.osx");
            }
        }
    }
}
