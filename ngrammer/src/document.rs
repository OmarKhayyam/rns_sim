use std::fmt;

pub struct DocumentMetadata {
    _internal_docid: usize,
    _is_path: bool,
    userprovided_docid: String,
}

impl DocumentMetadata {
    pub fn new(d: &Doc, internal_id: usize) -> Self {
        Self {
            _internal_docid: internal_id,
            _is_path: d.is_path,
            userprovided_docid: d.id.clone(),
        }
    }

    pub fn get_userdocid(&self) -> String {
        self.userprovided_docid.clone()
    }
}

pub struct EachDocument {
    md: DocumentMetadata,
    pub adseed: String,
}

impl EachDocument {
    pub fn new(dm: DocumentMetadata, d: &Doc) -> Self {
        Self {
            md: dm,
            adseed: d.text.clone(),
        }
    }

    pub fn _get_adseed(&self) -> String {
        self.adseed.clone()
    }

    pub fn get_metadata(&self) -> &DocumentMetadata {
        &self.md
    }
}

#[derive(Clone)]
pub struct Doc {
    pub id: String,
    is_path: bool,
    pub text: String, //this could be a path string or the actual contents
}

impl fmt::Display for Doc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "***Usergenid: {} Text: {}", self.id, &self.text[0..20])
    }
}

impl Doc {
    pub fn new(payload_text: String, is_path: bool, id: String) -> Self {
        Self {
            text: payload_text,
            is_path,
            id,
        }
    }
}
