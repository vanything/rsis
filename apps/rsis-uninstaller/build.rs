fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    for variable in [
        "RSIS_BRANDING_PRODUCT_NAME",
        "RSIS_BRANDING_VERSION",
        "RSIS_BRANDING_PUBLISHER",
        "RSIS_BRANDING_ICON",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }
    let product = std::env::var("RSIS_BRANDING_PRODUCT_NAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "RSIS Installer".to_string());
    let version = std::env::var("RSIS_BRANDING_VERSION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "0.1.0.0".to_string());
    let publisher = std::env::var("RSIS_BRANDING_PUBLISHER").unwrap_or_default();
    let default_icon =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rsis-runtime/assets/app.ico");
    let icon = std::env::var_os("RSIS_BRANDING_ICON")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_file())
        .unwrap_or(default_icon);
    let mut resource = winres::WindowsResource::new();
    if icon.is_file() {
        println!("cargo:rerun-if-changed={}", icon.display());
        resource.set_icon(&icon.to_string_lossy());
    }
    resource.set("ProductName", &product);
    resource.set("FileDescription", &format!("{product} Uninstaller"));
    resource.set("FileVersion", &version);
    resource.set("ProductVersion", &version);
    resource.set("OriginalFilename", "uninstall.exe");
    if !publisher.trim().is_empty() {
        resource.set("CompanyName", &publisher);
    }
    if let Err(error) = resource.compile() {
        panic!("failed to compile Windows resources: {error}");
    }
}
