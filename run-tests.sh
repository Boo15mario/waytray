#!/bin/bash
# Run the full test suite offline (the build harness executes this
# against the vendored tree and fails the build on failure).
set -e
cd "$(dirname "$0")"
cargo test --offline
