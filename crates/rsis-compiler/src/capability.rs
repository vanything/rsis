use rsis_ir::Platform;

pub struct CapabilityTarget {
    pub platform: Platform,
}

impl CapabilityTarget {
    pub fn new(platform: Platform) -> Self {
        Self { platform }
    }

    pub fn registry(&self) -> bool {
        self.platform == Platform::Windows
    }

    pub fn machine_environment(&self) -> bool {
        self.platform == Platform::Windows
    }

    pub fn reboot_replace(&self) -> bool {
        self.platform == Platform::Windows
    }

    pub fn services(&self) -> bool {
        self.platform == Platform::Windows
    }

    pub fn shared_files(&self) -> bool {
        self.platform == Platform::Windows
    }

    pub fn dll_registration(&self) -> bool {
        self.platform == Platform::Windows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_has_full_matrix() {
        let windows = CapabilityTarget::new(Platform::Windows);
        assert!(windows.registry());
        assert!(windows.machine_environment());
        assert!(windows.reboot_replace());
        assert!(windows.services());
        assert!(windows.shared_files());
        assert!(windows.dll_registration());
    }

    #[test]
    fn linux_has_no_registry() {
        let linux = CapabilityTarget::new(Platform::Linux);
        assert!(!linux.registry());
        assert!(!linux.reboot_replace());
        assert!(!linux.services());
        assert!(!linux.shared_files());
        assert!(!linux.dll_registration());
    }

    #[test]
    fn macos_has_no_registry() {
        let macos = CapabilityTarget::new(Platform::Macos);
        assert!(!macos.registry());
        assert!(!macos.services());
        assert!(!macos.shared_files());
        assert!(!macos.dll_registration());
    }
}
