# syntax=docker/dockerfile:1

# Builds one Rust service from services/ into an AWS Lambda container image.
#
# The context is the repository root, trimmed to the Cargo workspace by
# lambda.Dockerfile.dockerignore. Alchemy passes SERVICE and builds for the
# function's architecture. The build stage runs on the build machine's own
# platform and cross-compiles with cargo-lambda (Zig as the linker, glibc old
# enough for Lambda), so an arm64 image builds at native speed on x86 CI.

FROM --platform=$BUILDPLATFORM ghcr.io/cargo-lambda/cargo-lambda:1.9.2 AS build

ARG SERVICE
ARG TARGETARCH
RUN test -n "$SERVICE" || (echo "Pass --build-arg SERVICE=<crate in services/>" && exit 1)

WORKDIR /src
# rustup installs the toolchain rust-toolchain.toml pins on the first cargo call.
COPY rust-toolchain.toml ./
RUN cargo --version

COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    case "$TARGETARCH" in \
      arm64) architecture=--arm64 ;; \
      amd64) architecture=--x86-64 ;; \
      *) echo "Unsupported architecture $TARGETARCH" && exit 1 ;; \
    esac \
    && cargo lambda build --release --locked "$architecture" --package "$SERVICE" --bin "$SERVICE" \
    && cp "target/lambda/$SERVICE/bootstrap" /bootstrap

FROM public.ecr.aws/lambda/provided:al2023

COPY --from=build /bootstrap ${LAMBDA_RUNTIME_DIR}/bootstrap
CMD ["bootstrap"]
