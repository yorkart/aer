use std::sync::Arc;
use std::sync::Mutex;

use crate::state::StoreState;

#[derive(Debug, Clone, Default)]
pub struct InMemoryWorkOrderStore {
    pub(crate) state: Arc<Mutex<StoreState>>,
}
