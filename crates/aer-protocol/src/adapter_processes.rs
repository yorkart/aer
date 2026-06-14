use agent_execution_runtime::RuntimeError;

use crate::AckResponse;
use crate::ListBackgroundTerminalsResponse;
use crate::ListProcessesResponse;
use crate::ProcessIdRequest;
use crate::ProcessOutputResponse;
use crate::ProcessSnapshotResponse;
use crate::ResizeProcessRequest;
use crate::WriteStdinRequest;

use super::RuntimeProtocolAdapter;

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn list_processes(&self) -> Result<ListProcessesResponse, RuntimeError> {
        Ok(ListProcessesResponse {
            processes: self.runtime.list_processes()?,
        })
    }

    pub fn list_background_terminals(
        &self,
    ) -> Result<ListBackgroundTerminalsResponse, RuntimeError> {
        Ok(ListBackgroundTerminalsResponse {
            terminals: self.runtime.list_background_terminals()?,
        })
    }

    pub fn get_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.get_process(&request.process_id)?,
        })
    }

    pub fn read_process_output(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessOutputResponse, RuntimeError> {
        Ok(ProcessOutputResponse {
            output: self.runtime.read_process_output(&request.process_id)?,
        })
    }

    pub fn write_stdin(&self, request: WriteStdinRequest) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .write_stdin(&request.process_id, request.bytes)?;
        Ok(AckResponse::OK)
    }

    pub fn close_stdin(&self, request: ProcessIdRequest) -> Result<AckResponse, RuntimeError> {
        self.runtime.close_stdin(&request.process_id)?;
        Ok(AckResponse::OK)
    }

    pub fn resize_process(
        &self,
        request: ResizeProcessRequest,
    ) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .resize(&request.process_id, request.size.into())?;
        Ok(AckResponse::OK)
    }

    pub fn interrupt_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.interrupt_process(&request.process_id)?,
        })
    }

    pub fn terminate_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.terminate_process(&request.process_id)?,
        })
    }
}
