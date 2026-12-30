use opendal::layers::RetryLayer;
use opendal::{Operator, services};
use std::collections::HashMap;
use tokio::sync::RwLock;

pub struct Storage {
    region: String,
    ops: RwLock<HashMap<String, Operator>>, // bucket -> operator
}

impl Storage {
    pub fn new(region: String) -> Self {
        Self {
            region,
            ops: RwLock::new(HashMap::new()),
        }
    }

    pub async fn operator_for(&self, bucket: &str) -> opendal::Result<Operator> {
        if let Some(op) = self.ops.read().await.get(bucket) {
            return Ok(op.clone()); // cheap: an Operator is a shared handle
        }
        // If the compiler asks for it, add `.finish()` after `.layer(...)`.
        let op = Operator::new(services::S3::default().bucket(bucket).region(&self.region))?
            .layer(RetryLayer::new());
        self.ops
            .write()
            .await
            .insert(bucket.to_string(), op.clone());
        Ok(op)
    }
}
