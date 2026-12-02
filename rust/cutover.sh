#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_SRC="${REPO_ROOT}/rust/app/target/release/west"
INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
DEST="${INSTALL_DIR}/west"
BACKUP="${INSTALL_DIR}/west-python.bak"

echo "=== Cutover: standalone pure-Rust west ==="
echo "1) Build release binary (${BIN_SRC})"
read -r -p "Press Enter to build (Ctrl-C to abort)..."
cargo build --release --manifest-path "${REPO_ROOT}/rust/app/Cargo.toml"

echo ""
echo "2) Verify pure-Rust binary (--version and cargo test)"
"${BIN_SRC}" --version
cargo test --manifest-path "${REPO_ROOT}/rust/app/Cargo.toml"

echo ""
echo "3) Install ${BIN_SRC} -> ${DEST} (keeping backup at ${BACKUP})"
read -r -p "Press Enter to switch ${DEST} to Rust west (Ctrl-C to keep side-by-side)..."
if [ -e "${DEST}" ] && [ ! -e "${BACKUP}" ]; then
    cp -a "${DEST}" "${BACKUP}"
    echo "Backed up original west to ${BACKUP}"
fi
install -m 0755 "${BIN_SRC}" "${DEST}"

echo ""
echo "4) Verify installed binary:"
which west
west --version
echo ""
echo "Rollback command if needed:"
echo "  mv -f \"${BACKUP}\" \"${DEST}\""
