fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let day_seconds = seconds % 86_400;
    println!(
        "cargo:rustc-env=CERVUS_BUILD_STAMP={:02}:{:02}:{:02} UTC ({seconds})",
        day_seconds / 3600,
        day_seconds / 60 % 60,
        day_seconds % 60
    );
    slint_build::compile_with_config(
        "ui/main.slint",
        slint_build::CompilerConfiguration::new()
            .with_debug_info(std::env::var("PROFILE").is_ok_and(|profile| profile != "release")),
    )?;
    // Share the static Spanish copy with worker threads without accessing a
    // Slint global outside its event loop. Texts remains the source of truth.
    println!("cargo:rerun-if-changed=ui/texts.slint");
    let source = std::fs::read_to_string("ui/texts.slint")?;
    let mut constants = String::new();
    for line in source.lines() {
        let Some(property) = line.trim().strip_prefix("out property <string> ") else {
            continue;
        };
        let (name, value) = property.split_once(':').ok_or("invalid Texts property")?;
        let value = value
            .trim()
            .strip_suffix(';')
            .ok_or("invalid Texts value")?;
        if !value.starts_with('"') || !value.ends_with('"') {
            return Err("shared Texts values must be string literals".into());
        }
        let name = name.replace('-', "_").to_ascii_uppercase();
        constants.push_str(&format!("pub const {name}: &str = {value};\n"));
    }
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    std::fs::write(output.join("ui_copy.rs"), constants)?;
    Ok(())
}
