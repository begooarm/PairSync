fn main() {
    println!("cargo:rerun-if-changed=design/PairSync-crt.ico");
    println!("cargo:rerun-if-changed=icon.rc");
    if std::env::var("TARGET").unwrap() == "x86_64-pc-windows-gnu" {
        let dest = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("icon.o");
        let status = std::process::Command::new("windres")
            .arg("--preprocessor=type")
            .args(["-i", "icon.rc", "-O", "coff", "-o"])
            .arg(&dest)
            .status()
            .expect("MSYS2 windres required");
        assert!(status.success());
        println!("cargo:rustc-link-arg={}", dest.display());
    }
}
