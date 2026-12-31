# Dockerfile
FROM rust:1 AS build
WORKDIR /app
COPY . .
RUN cargo build --release

FROM gcr.io/distroless/cc-debian12
COPY --from=build /app/target/release/ngrammer /ngrammer
ENTRYPOINT ["/ngrammer"]
