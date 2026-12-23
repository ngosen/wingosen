// Shared by the build scripts of the DLL and the tray: puts a VERSIONINFO
// resource in the Windows binary, so its Properties show the product and
// the version from the workspace Cargo.toml, and the app icon in the DLL. Nothing happens for other
// targets, so the Linux tests build as before.

/// `dll`: the file is a DLL (VFT_DLL), else a program (VFT_APP).
fn versioninfo(description: &str, dll: bool) {
    println!("cargo:rerun-if-changed=../../tools/build/versioninfo.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The resource compiler comes with llvm-mingw (tools/build/Dockerfile);
    // an MSVC build goes without version information.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:warning=no VERSIONINFO: built for MSVC");
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let parts: Vec<u16> = version.split('.').map(|p| p.parse().expect("x.y.z version")).collect();
    assert_eq!(parts.len(), 3, "x.y.z version, got {version}");
    let (major, minor, patch) = (parts[0], parts[1], parts[2]);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("versioninfo.rc");
    let obj = out.join("versioninfo.o");
    // UTF-8 text: the strings are stored as UTF-16 in the binary.
    let text = format!(
        r#"#pragma code_page(65001)
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE {filetype}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Ngó Sen"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Ngó Sen"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "GNU GPL v3"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        filetype = if dll { 2 } else { 1 },
    );
    std::fs::write(&rc, text).unwrap();
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "x86_64" => "x86_64",
        "x86" => "i686",
        other => panic!("no resource compiler for {other}"),
    };
    let windres = format!("{arch}-w64-mingw32-windres");
    println!("cargo:rerun-if-env-changed=WINGOSEN_VERSIONINFO");
    // A compiler added to PATH later is found on the next build.
    println!("cargo:rerun-if-env-changed=PATH");
    // tools/build/build.sh requires the resource; a type check elsewhere
    // (no link, maybe no llvm-mingw) goes on without it.
    let required = std::env::var("WINGOSEN_VERSIONINFO").as_deref() == Ok("required");
    if !required && std::process::Command::new(&windres).arg("--version").output().is_err() {
        println!("cargo:warning=no VERSIONINFO: {windres} not found");
        return;
    }
    if dll {
        // The DLL is registered as the keyboard's icon file: without one, Windows' keyboard lists show a blank tile.
        let icon = format!("{}/../../settings/ngosen.ico", std::env::var("CARGO_MANIFEST_DIR").unwrap());
        println!("cargo:rerun-if-changed={icon}");
        let text = std::fs::read_to_string(&rc).unwrap();
        std::fs::write(&rc, format!("{text}1 ICON \"{icon}\"\n")).unwrap();
    }
    let status = std::process::Command::new(&windres)
        // llvm-mingw ignores `#pragma code_page`: without this "Ngó" reads "NgÃ³".
        .arg("--codepage=65001")
        .arg("-i")
        .arg(&rc)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("windres from llvm-mingw");
    assert!(status.success(), "windres failed on {}", rc.display());
    println!("cargo:rustc-link-arg={}", obj.display());
}
