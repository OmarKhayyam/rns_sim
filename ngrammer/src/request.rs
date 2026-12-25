use crate::config::Config;
use crate::document::EachDocument;

pub struct UserRequest {
    pub doclist: Vec<EachDocument>,
    cfg: Config,
}

impl UserRequest {
    pub fn new(c: Config) -> Self {
        Self {
            cfg: c,
            doclist: vec![],
        }
    }

    pub fn get_config(&self) -> &Config {
        &self.cfg
    }
}
