fn locales() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut found: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| {
            let code = p.file_stem()?.to_str()?.to_string();
            (!code.starts_with('_')).then_some((code, p))
        })
        .collect();
    found.sort();
    let mut out = String::from("pub static LOCALES: &[(&str, &str)] = &[\n");
    for (code, path) in &found {
        out += &format!("    ({code:?}, include_str!({:?})),\n", path.display().to_string());
    }
    out += "];\n";
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    std::fs::write(dest, out).expect("write locales.rs");
}

#[cfg(windows)]
fn emit_bin_rc(bin: &str, product: &str, description: &str, filename: &str) {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let ico = manifest_dir.join("..").join("..").join("assests").join("EasyShell_logo.ico");
    println!("cargo:rerun-if-changed={}", ico.display());

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u32> = ver.split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    let commas = format!("{},{},{},0", n.first().unwrap_or(&0), n.get(1).unwrap_or(&0), n.get(2).unwrap_or(&0));

    let ico_line = if ico.exists() {
        let escaped = ico.display().to_string().replace('\\', "/");
        format!("1 ICON \"{escaped}\"\n")
    } else {
        String::new()
    };

    let rc = format!(
        "{ico_line}1 VERSIONINFO\nFILEVERSION {commas}\nPRODUCTVERSION {commas}\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"CompanyName\", \"EasyShell\"\n      VALUE \"FileDescription\", \"{description}\"\n      VALUE \"ProductName\", \"{product}\"\n      VALUE \"FileVersion\", \"{ver}\"\n      VALUE \"ProductVersion\", \"{ver}\"\n      VALUE \"OriginalFilename\", \"{filename}\"\n      VALUE \"LegalCopyright\", \"MIT License\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x0409, 0x04B0\n  END\nEND\n"
    );
    let rc_path = out.join(format!("{bin}.rc"));
    std::fs::write(&rc_path, rc).expect("write rc");
    embed_resource::compile_for(&rc_path, [bin], embed_resource::NONE)
        .manifest_optional()
        .expect("embed binary resources");
}

#[cfg(windows)]
fn app_resources() {
    emit_bin_rc(
        "EasyShell",
        "EasyShell",
        "EasyShell - Modern Dock, Menu Bar & EasyStats for Windows",
        "EasyShell.exe",
    );
    emit_bin_rc(
        "EasyShellHub",
        "EasyShell Hub",
        "EasyShell Hub - Settings & Control Center",
        "EasyShellHub.exe",
    );
}

fn main() {
    locales();
    #[cfg(windows)]
    app_resources();
}
