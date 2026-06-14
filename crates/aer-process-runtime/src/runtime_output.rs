use tokio::sync::mpsc;

use crate::LocalProcessRuntimeError;

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct CollectedOutput {
    pub(crate) text: String,
    pub(crate) truncated: bool,
}

pub(crate) async fn collect_stream(
    mut rx: mpsc::Receiver<Vec<u8>>,
    output_bytes_cap: usize,
) -> CollectedOutput {
    let mut bytes = Vec::new();
    let mut truncated = false;

    while let Some(chunk) = rx.recv().await {
        if bytes.len() >= output_bytes_cap {
            truncated = true;
            continue;
        }

        let remaining = output_bytes_cap - bytes.len();
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            truncated = true;
        } else {
            bytes.extend_from_slice(&chunk);
        }
    }

    CollectedOutput {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
    }
}

pub(crate) async fn join_output(
    task: tokio::task::JoinHandle<CollectedOutput>,
) -> Result<CollectedOutput, LocalProcessRuntimeError> {
    task.await.map_err(LocalProcessRuntimeError::JoinOutput)
}

pub(crate) fn append_capped(bytes: &mut Vec<u8>, truncated: &mut bool, chunk: &[u8], cap: usize) {
    if bytes.len() >= cap {
        *truncated = true;
        return;
    }

    let remaining = cap - bytes.len();
    if chunk.len() > remaining {
        bytes.extend_from_slice(&chunk[..remaining]);
        *truncated = true;
    } else {
        bytes.extend_from_slice(chunk);
    }
}
