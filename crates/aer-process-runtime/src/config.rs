use codex_protocol::config_types::WindowsSandboxLevel;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_pty::DEFAULT_OUTPUT_BYTES_CAP;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalProcessRuntimeConfig {
    pub timeout_ms: u64,
    pub output_bytes_cap: usize,
    pub inherit_parent_env: bool,
    pub sandbox: LocalProcessSandboxConfig,
}

impl Default for LocalProcessRuntimeConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            output_bytes_cap: DEFAULT_OUTPUT_BYTES_CAP,
            inherit_parent_env: true,
            sandbox: LocalProcessSandboxConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalProcessSandboxConfig {
    pub enabled: bool,
    pub codex_linux_sandbox_exe: Option<AbsolutePathBuf>,
    pub use_legacy_landlock: bool,
    pub windows_sandbox_level: WindowsSandboxLevel,
    pub windows_sandbox_private_desktop: bool,
}

impl Default for LocalProcessSandboxConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            codex_linux_sandbox_exe: None,
            use_legacy_landlock: false,
            windows_sandbox_level: WindowsSandboxLevel::Disabled,
            windows_sandbox_private_desktop: false,
        }
    }
}
