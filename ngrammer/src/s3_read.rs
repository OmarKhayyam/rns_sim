use crate::api_errors::reject;
use crate::document::Doc;
use crate::document_read_errors::ReadFailure;
use crate::limits::{MAX_DOC_BYTES, PARALLEL_READS};
use crate::request_types::PathDoc;
use crate::storage::Storage;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures::{StreamExt, TryStreamExt, stream};
use opendal::ErrorKind;

fn parse_s3(path: &str) -> Result<(&str, &str), Response> {
    match path
        .strip_prefix("s3://")
        .and_then(|rest| rest.split_once('/'))
    {
        Some((bucket, key)) if !bucket.is_empty() && !key.is_empty() => Ok((bucket, key)),
        _ => Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_location",
            format!("{path}: only s3://bucket/key locations are accepted"),
        )),
    }
}

async fn read_doc(
    storage: &Storage,
    path: String,
    bucket: String,
    key: String,
) -> Result<String, ReadFailure> {
    let op = storage.operator_for(&bucket).await.map_err(|e| {
        tracing::error!(%path, error = %e, "could not create storage operator");
        ReadFailure::Unavailable(path.clone())
    })?;

    let bytes = op
        .read_with(&key)
        .range(0..MAX_DOC_BYTES + 1)
        .await
        .map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied => ReadFailure::Denied(path.clone()),
            ErrorKind::NotFound => ReadFailure::NotFound(path.clone()),
            _ => {
                tracing::error!(%path, error = %e, "storage read failed");
                ReadFailure::Unavailable(path.clone())
            }
        })?;

    if bytes.len() as u64 > MAX_DOC_BYTES {
        return Err(ReadFailure::TooLarge(path));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| ReadFailure::NotText(path))
}

pub async fn read_all(storage: &Storage, docs: &[PathDoc]) -> Result<Vec<Doc>, Response> {
    // 1. Check every location's syntax before any S3 call: a malformed manifest costs nothing.
    let targets = docs
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let (bucket, key) = parse_s3(&d.path)?;
            Ok((
                i,
                d.effective_id(),
                d.path.clone(),
                bucket.to_string(),
                key.to_string(),
            ))
        })
        .collect::<Result<Vec<_>, Response>>()?;

    // 2. Read, up to PARALLEL_READS at once; the first failure ends everything.
    let mut read: Vec<(usize, Doc)> = stream::iter(targets)
        .map(|(i, id, path, bucket, key)| async move {
            let text = read_doc(storage, path, bucket, key).await?;
            Ok::<(usize, Doc), ReadFailure>((i, Doc::new(text, false, id)))
        })
        .buffer_unordered(PARALLEL_READS)
        .try_collect()
        .await
        .map_err(IntoResponse::into_response)?;

    // 3. Restore request order.
    read.sort_unstable_by_key(|(i, _)| *i);
    Ok(read.into_iter().map(|(_, doc)| doc).collect())
}
