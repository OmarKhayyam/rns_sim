use ngrammer::auth::{KeySource, Verifier};
use ngrammer::config::AuthConfig;
use ngrammer::config::Config;
use ngrammer::document::Doc;
use ngrammer::s3_read::read_all;
use ngrammer::similarity_computation_api::cluster_docs;
use ngrammer::request_types::PathDoc;
use ngrammer::server::{AppState, app};
use ngrammer::storage::Storage;
use std::{collections::HashMap, process::ExitCode, sync::Arc, time::Instant};
use clap::{Args, Parser, Subcommand};

// Command line infra
#[derive(Parser)]
#[command(name = "ngrammer", version, about = "Near-duplicate document detection with MinHash")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the HTTP server
    Serve(ServeArgs),
    /// Cluster a set of documents once and write the result
    Cluster(ClusterArgs),
}

#[derive(Args)]
struct ServeArgs {
    /// Port to listen on
    #[arg(long, env = "PORT", default_value_t = 8087)]
    port: u16,
}

#[derive(Args)]
struct ClusterArgs {
    /// Where to read documents: s3://bucket/prefix/ or a local folder
    #[arg(long)]
    input: String,
    /// Where to write the result: s3://bucket/key.json or a local file
    #[arg(long)]
    output: String,
    /// Similarity threshold, from 0 up to (not including) 1
    #[arg(long, env = "SIMILARITY_THRESHOLD", default_value_t = 0.8)]
    threshold: f32,
    /// Shingle size in words
    #[arg(long, env = "SHINGLE_WINDOW", default_value_t = 3)]
    window: u8,
}

// Exit codes for batch mode, so pipelines can tell failures apart.
const EXIT_BAD_INPUT: u8 = 2; // invalid settings or locations
const EXIT_STORAGE: u8 = 3; // could not read input or write output
const EXIT_CLUSTERING: u8 = 4; // clustering itself failed

#[tokio::main]
async fn main() -> ExitCode {
    // Logs go to stderr, so a batch job's stdout stays clean.
    tracing_subscriber::fmt().with_writer(std::io::stderr).init();

    match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
        Command::Cluster(args) => cluster(args).await,
    }
}


async fn serve(args: ServeArgs) -> ExitCode {
    let auth = match AuthConfig::from_env() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("invalid auth settings: {e}");
            return ExitCode::from(EXIT_BAD_INPUT);
        }
    };
    let Ok(region) = std::env::var("AWS_REGION") else {
        eprintln!("set AWS_REGION, e.g. ap-south-1");
        return ExitCode::from(EXIT_BAD_INPUT);
    };

    let verifier = Verifier::new(
        KeySource::remote(&auth.jwks_url),
        &auth.issuer,
        &auth.audience,
    );
    let tenants = HashMap::from([("pilot-client".to_string(), "pilot".to_string())]);
    let state = AppState {
        verifier: Arc::new(verifier),
        tenants: Arc::new(tenants),
        storage: Arc::new(Storage::new(region)),
    };

    let bindstr = format!("0.0.0.0:{}", args.port);
    let listener = match tokio::net::TcpListener::bind(&bindstr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("could not listen on {bindstr}: {e}");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(%bindstr, "listening");
    if let Err(e) = axum::serve(listener, app(state)).await {
        tracing::error!(error = %e, "server stopped with an error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

//Batch/Commandline

async fn cluster(args: ClusterArgs) -> ExitCode {
    let start = Instant::now();

    let cfg = Config::new(args.window, args.threshold);
    if let Err(e) = cfg.validate() {
        eprintln!("invalid settings: {e}");
        return ExitCode::from(EXIT_BAD_INPUT);
    }

    // The Region is only used for S3 locations; a local-only run doesn't need it.
    let storage = Storage::new(std::env::var("AWS_REGION").unwrap_or_default());

    let docs = match load_input(&storage, &args.input).await {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(EXIT_STORAGE);
        }
    };
    let count = docs.len();
    eprintln!("read {count} documents from {}", args.input);

    let result = match tokio::task::spawn_blocking(move || cluster_docs(&docs, cfg)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            eprintln!("clustering failed: {e}");
            return ExitCode::from(EXIT_CLUSTERING);
        }
        Err(e) => {
            eprintln!("clustering stopped unexpectedly: {e}");
            return ExitCode::from(EXIT_CLUSTERING);
        }
    };

    let json = serde_json::to_vec_pretty(&result).expect("cluster result serializes to JSON");
    if let Err(e) = write_output(&storage, &args.output, json).await {
        eprintln!("{e}");
        return ExitCode::from(EXIT_STORAGE);
    }

    eprintln!(
        "clustered {count} documents in {:.1?}; result written to {}",
        start.elapsed(),
        args.output
    );
    ExitCode::SUCCESS
}

/// Reads every document under an S3 prefix, or every file in a local folder.
async fn load_input(storage: &Storage, input: &str) -> Result<Vec<Doc>, String> {
    if let Some(rest) = input.strip_prefix("s3://") {
        let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
        if bucket.is_empty() {
            return Err(format!("{input}: expected s3://bucket/prefix/"));
        }
        let keys = storage
            .list_keys(bucket, prefix)
            .await
            .map_err(|e| format!("could not list {input}: {e}"))?;
        if keys.is_empty() {
            return Err(format!("no objects found under {input}"));
        }
        let docs: Vec<PathDoc> = keys
            .into_iter()
            .map(|key| PathDoc {
                id: None, // id = the object key
                path: format!("s3://{bucket}/{key}"),
            })
            .collect();
        read_all(storage, &docs).await.map_err(|e| e.to_string())
    } else {
        read_local_folder(input)
    }
}

/// Reads each file in a folder (not its subfolders) as one document, id = file name.
fn read_local_folder(dir: &str) -> Result<Vec<Doc>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("could not open folder {dir}: {e}"))?;
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    paths.sort(); // same order on every run

    paths
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("could not read {}: {e}", p.display()))?;
            let id = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            Ok(Doc::new(text, false, id))
        })
        .collect()
}

/// Writes the result to s3://bucket/key or a local file.
async fn write_output(storage: &Storage, output: &str, bytes: Vec<u8>) -> Result<(), String> {
    if let Some(rest) = output.strip_prefix("s3://") {
        let (bucket, key) = rest
            .split_once('/')
            .filter(|(b, k)| !b.is_empty() && !k.is_empty())
            .ok_or_else(|| format!("{output}: expected s3://bucket/key"))?;
        let op = storage
            .operator_for(bucket)
            .await
            .map_err(|e| format!("could not write {output}: {e}"))?;
        op.write(key, bytes)
            .await
            .map(|_| ())
            .map_err(|e| format!("could not write {output}: {e}"))
    } else {
        std::fs::write(output, bytes).map_err(|e| format!("could not write {output}: {e}"))
    }
}
