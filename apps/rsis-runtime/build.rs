fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winres::WindowsResource::new();
    resource.set_manifest(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>"#,
    );
    for variable in [
        "RSIS_BRANDING_PRODUCT_NAME",
        "RSIS_BRANDING_VERSION",
        "RSIS_BRANDING_PUBLISHER",
        "RSIS_BRANDING_DESCRIPTION",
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
    let description = std::env::var("RSIS_BRANDING_DESCRIPTION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| product.clone());
    let default_icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app.ico");
    let icon = std::env::var_os("RSIS_BRANDING_ICON")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_file())
        .unwrap_or(default_icon);
    if icon.is_file() {
        println!("cargo:rerun-if-changed={}", icon.display());
        resource.set_icon(&icon.to_string_lossy());
    }
    let rail = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/rail.ico");
    if std::path::Path::new(rail).exists() {
        resource.set_icon_with_id(rail, "2");
    }
    resource.set("ProductName", &product);
    resource.set("FileDescription", &description);
    resource.set("FileVersion", &version);
    resource.set("ProductVersion", &version);
    resource.set("OriginalFilename", "setup.exe");
    if !publisher.trim().is_empty() {
        resource.set("CompanyName", &publisher);
    }
    if let Err(error) = resource.compile() {
        panic!("failed to compile Windows resources: {error}");
    }
}
