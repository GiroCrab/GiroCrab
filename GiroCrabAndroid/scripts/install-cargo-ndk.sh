#!/usr/bin/env bash
# Keep local builds, CI, nightly and release on the same cargo-ndk and dependency lock.
set -euo pipefail
exec cargo install cargo-ndk --version '=4.1.2' --locked
