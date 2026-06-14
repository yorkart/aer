use std::net::SocketAddr;
use std::sync::Arc;

use aer_exec_policy::PolicyAssessment;
use aer_work_order::CommandRequest;
use aer_work_order::ExecutionMode;
use codex_network_proxy::ConfigReloader;
use codex_network_proxy::ConfigReloaderFuture;
use codex_network_proxy::ConfigState;
use codex_network_proxy::NetworkProxy;
use codex_network_proxy::NetworkProxyConfig;
use codex_network_proxy::NetworkProxyConstraints;
use codex_network_proxy::NetworkProxyState;
use codex_network_proxy::build_config_state;
use codex_utils_absolute_path::AbsolutePathBuf;

pub(crate) struct StaticReloader {
    pub(crate) state: ConfigState,
}

impl ConfigReloader for StaticReloader {
    fn source_label(&self) -> String {
        "test network proxy config".to_string()
    }

    fn maybe_reload(&self) -> ConfigReloaderFuture<'_, Option<ConfigState>> {
        Box::pin(async { Ok(None) })
    }

    fn reload_now(&self) -> ConfigReloaderFuture<'_, ConfigState> {
        Box::pin(async { Ok(self.state.clone()) })
    }
}

pub(crate) fn command(argv: &[&str]) -> Result<CommandRequest, Box<dyn std::error::Error>> {
    Ok(CommandRequest::new(
        "session-1",
        AbsolutePathBuf::try_from(std::env::current_dir()?)?,
        argv.iter().map(|part| (*part).to_string()).collect(),
        ExecutionMode::NonInteractive,
    ))
}

pub(crate) fn assessment(bypass_sandbox: bool) -> PolicyAssessment {
    PolicyAssessment {
        decision: aer_exec_policy::PolicyAssessmentDecision::Allow,
        reason: None,
        evaluated_commands: Vec::new(),
        used_complex_parsing: false,
        bypass_sandbox,
    }
}

pub(crate) fn test_network_proxy() -> Result<Arc<NetworkProxy>, Box<dyn std::error::Error>> {
    let state = build_config_state(
        serde_json::from_str::<NetworkProxyConfig>(r#"{"network":{"enabled":true}}"#)?,
        NetworkProxyConstraints::default(),
    )?;
    let reloader = Arc::new(StaticReloader {
        state: state.clone(),
    });
    let proxy_state = Arc::new(NetworkProxyState::with_reloader(state, reloader));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(Arc::new(
        runtime.block_on(
            NetworkProxy::builder()
                .state(proxy_state)
                .managed_by_codex(false)
                .http_addr("127.0.0.1:18080".parse::<SocketAddr>()?)
                .socks_addr("127.0.0.1:18081".parse::<SocketAddr>()?)
                .build(),
        )?,
    ))
}

pub(crate) fn wait_until(mut condition: impl FnMut() -> bool) {
    for _ in 0..50 {
        if condition() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
