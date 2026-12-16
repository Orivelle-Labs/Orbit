use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/vault/DeviceKey.swift");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    for var in ["DEVELOPER_DIR", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let swift = Command::new("/usr/bin/xcrun")
        .args(["--find", "swiftc"])
        .output()
        .expect("locate swiftc");
    assert!(
        swift.status.success(),
        "Swift compiler required for Secure Enclave"
    );
    let compiler = PathBuf::from(String::from_utf8(swift.stdout).unwrap().trim());
    let target = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "15.0".into());
    let status = Command::new(&compiler)
        .args([
            "-parse-as-library",
            "-O",
            "-emit-library",
            "-static",
            "-target",
        ])
        .arg(format!("arm64-apple-macosx{target}"))
        .args(["-module-name", "OrbitDeviceKey", "-module-cache-path"])
        .arg(out.join("swift-cache"))
        .args(["src/vault/DeviceKey.swift", "-o"])
        .arg(out.join("libOrbitDeviceKey.a"))
        .status()
        .expect("build Secure Enclave bridge");
    assert!(status.success(), "Secure Enclave bridge compilation failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    let swift_libs = compiler
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", swift_libs.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=OrbitDeviceKey");
    for framework in ["CryptoKit", "Security", "Foundation", "LocalAuthentication"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
