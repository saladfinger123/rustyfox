#!/usr/bin/env bash
# Phase 0 WSL2 Ubuntu-24.04 bootstrap for morluto/rea ONLY.
# Strict host split: WSL2 is used exclusively for Phase 1 offline reverse engineering
# on native ext4 (~/work/foxmail-sample). No Rust toolchain is installed here.
set -euo pipefail

echo "=== RustyFox Phase 0: WSL2 Ubuntu-24.04 REA Bootstrap ==="
uname -a

# 1. Install base Linux analysis & archive extraction tools + OpenJDK 21
echo "--- Installing apt dependencies (binutils, p7zip-full, unzip, innoextract, openjdk-21-jdk-headless, xz-utils, curl) ---"
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -qq
sudo apt-get install -y -qq \
  binutils \
  curl \
  xz-utils \
  procps \
  p7zip-full \
  unzip \
  cabextract \
  innoextract \
  file \
  sqlite3 \
  openjdk-21-jdk-headless

# Optional: install rizin if available in Ubuntu 24.04 repos (non-fatal if absent)
if apt-cache show rizin >/dev/null 2>&1; then
  sudo apt-get install -y -qq rizin
elif apt-cache show radare2 >/dev/null 2>&1; then
  sudo apt-get install -y -qq radare2
fi

# 2. Ensure native Linux arm64 Node.js 24+ in ~/.local/bin (ahead of Windows interop PATH)
ensure_node24() {
  export PATH="$HOME/.local/bin:$PATH"
  if [ -x "$HOME/.local/bin/node" ]; then
    local major
    major="$("$HOME/.local/bin/node" -p 'parseInt(process.versions.node.split(".")[0], 10)')"
    if [ "$major" -ge 24 ]; then
      echo "Linux arm64 Node.js already ready: $("$HOME/.local/bin/node" -v)"
      return 0
    fi
  fi

  echo "Resolving latest Node.js 24.x linux-arm64 release..."
  local tarball_name
  tarball_name="$(curl -fsSL https://nodejs.org/dist/latest-v24.x/SHASUMS256.txt | awk '/linux-arm64\.tar\.xz$/ {print $2; exit}')"
  if [ -z "$tarball_name" ]; then
    echo "Failed to resolve latest Node 24 linux-arm64 tarball" >&2
    exit 1
  fi
  local dir_name="${tarball_name%.tar.xz}"
  local dest="$HOME/.local/${dir_name}"
  if [ ! -x "$dest/bin/node" ]; then
    echo "Downloading https://nodejs.org/dist/latest-v24.x/${tarball_name}..."
    mkdir -p "$HOME/.local"
    local tmp_tar="/tmp/${tarball_name}"
    curl -fsSL "https://nodejs.org/dist/latest-v24.x/${tarball_name}" -o "$tmp_tar"
    tar -xJf "$tmp_tar" -C "$HOME/.local"
    rm -f "$tmp_tar"
  fi
  mkdir -p "$HOME/.local/bin"
  ln -sf "$dest/bin/node" "$HOME/.local/bin/node"
  ln -sf "$dest/bin/npm" "$HOME/.local/bin/npm"
  ln -sf "$dest/bin/npx" "$HOME/.local/bin/npx"
  if ! grep -q 'HOME/.local/bin' "$HOME/.bashrc" 2>/dev/null; then
    echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.bashrc"
  fi
  echo "Installed Linux arm64 Node.js: $("$HOME/.local/bin/node" -v) ($("$HOME/.local/bin/node" -p 'process.platform + " " + process.arch'))"
}

ensure_node24

# 3. Install rea-agents locally in WSL2 ext4 (~/.local/rea-cli)
REA_DIR="$HOME/.local/rea-cli"
mkdir -p "$REA_DIR" "$HOME/work"
echo "Installing/updating rea-agents@latest in ${REA_DIR}..."
(cd "$REA_DIR" && [ -f package.json ] || "$HOME/.local/bin/npm" init -y >/dev/null)
(cd "$REA_DIR" && "$HOME/.local/bin/npm" install --no-audit --no-fund rea-agents@latest)
ln -sf "$REA_DIR/node_modules/.bin/rea" "$HOME/.local/bin/rea"
ln -sf "$REA_DIR/node_modules/.bin/rea-agents" "$HOME/.local/bin/rea-agents"

# 4. Summary & REA doctor
echo "--- Installed WSL2 Tool Versions ---"
"$HOME/.local/bin/node" -p "'node ' + process.version + ' (' + process.platform + ' ' + process.arch + ')'"
java -version 2>&1 | head -n 1
for tool in objdump strings readelf 7z unzip cabextract innoextract sqlite3 rizin radare2 rea rea-agents; do
  if command -v "$tool" >/dev/null 2>&1; then
    echo "  [OK] $tool -> $(command -v "$tool")"
  else
    echo "  [--] $tool (not installed)"
  fi
done

echo "--- Running rea-agents doctor ---"
"$HOME/.local/bin/rea-agents" doctor || true
