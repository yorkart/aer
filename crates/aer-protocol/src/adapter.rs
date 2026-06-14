use agent_execution_runtime::AgentExecutionRuntime;

#[derive(Debug, Clone, Copy)]
pub struct RuntimeProtocolAdapter<'a> {
    pub(crate) runtime: &'a AgentExecutionRuntime,
}

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn new(runtime: &'a AgentExecutionRuntime) -> Self {
        Self { runtime }
    }
}
