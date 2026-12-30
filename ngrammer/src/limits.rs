/// Largest document accepted, in bytes.
pub const MAX_DOC_BYTES: u64 = 1_000_000;
/// Most documents accepted in one request.
pub const MAX_DOCS: usize = 10_000;
/// Most S3 reads in flight at once.
pub const PARALLEL_READS: usize = 16;
