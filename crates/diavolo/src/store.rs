use super::data::Data;
use super::engine::Engine;

use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Store {
    pub engine: Engine,
    pub data: Arc<Mutex<Data>>,
}

impl Store {
    pub fn new(engine: Engine, data: Data) -> Store {
        Store {
            engine,
            data: Arc::new(Mutex::new(data)),
        }
    }
}
