#!/bin/bash

# Lnk installer script
# Downloads and installs the latest release of lnk

set -e

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

# GitHub repository
REPO="yarlson/lnk"
INSTALL_DIR="${INSTALL_DIR:-/usr/local/bin}"
BINARY_NAME="lnk"

# Fallback version if redirect fails
FALLBACK_VERSION="v0.10.0"

# Detect OS and architecture
detect_platform() {
    local os arch

    # Detect OS
    case "$(uname -s)" in
        Linux)   os="Linux" ;;
        Darwin)  os="Darwin" ;;
        MINGW*|MSYS*|CYGWIN*) os="Windows" ;;
        *)
            echo -e "${RED}Error: Unsupported operating system $(uname -s)${NC}" >&2
            exit 1
            ;;
    esac

    # Detect architecture
    case "$(uname -m)" in
        x86_64|amd64) arch="x86_64" ;;
        arm64|aarch64) arch="arm64" ;;
        *)
            echo -e "${RED}Error: Unsupported architecture $(uname -m)${NC}" >&2
            exit 1
            ;;
    esac

    if [ "$os" = "Windows" ] && [ "$arch" = "arm64" ]; then
        echo -e "${RED}Error: Windows arm64 is not supported. No release is built for it.${NC}" >&2
        exit 1
    fi

    echo "${os}_${arch}"
}

# Get latest version by following redirect
get_latest_version() {
    echo -e "${BLUE}Getting latest release version...${NC}" >&2

    # Get redirect location from releases/latest
    local redirect_url
    redirect_url=$(curl -fsSI "https://github.com/${REPO}/releases/latest" | grep -i "^location:" | sed 's/\r$//' | cut -d' ' -f2-)

    if [ -z "$redirect_url" ]; then
        echo -e "${YELLOW}⚠ Could not get redirect URL, using fallback version ${FALLBACK_VERSION}${NC}" >&2
        echo "$FALLBACK_VERSION"
        return 0
    fi

    # Extract version from redirect URL (format: https://github.com/user/repo/releases/tag/v1.2.3)
    local version
    version=$(echo "$redirect_url" | sed -E 's|.*/releases/tag/([^/]*)\s*$|\1|')

    if [ -z "$version" ] || [ "$version" = "$redirect_url" ]; then
        echo -e "${YELLOW}⚠ Could not parse version from redirect URL: $redirect_url${NC}" >&2
        echo -e "${YELLOW}Using fallback version ${FALLBACK_VERSION}${NC}" >&2
        echo "$FALLBACK_VERSION"
        return 0
    fi

    echo "$version"
}

# Get version to install
get_version() {
    # Allow override via environment variable
    if [ -n "$LNK_VERSION" ]; then
        echo "$LNK_VERSION"
    elif [ -n "$1" ]; then
        echo "$1"
    else
        get_latest_version
    fi
}

# Compare the archive with the release checksums; only a missing hash tool skips this
verify_checksum() {
    local filename="$1" checksums_url="$2" expected actual

    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$tmp_dir/$filename" | awk '{print $1}')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$tmp_dir/$filename" | awk '{print $1}')
    else
        echo -e "${YELLOW}⚠ sha256sum and shasum not found, skipping checksum verification${NC}" >&2
        return 0
    fi

    if ! curl -fsSL "$checksums_url" -o "$tmp_dir/checksums.txt"; then
        echo -e "${RED}Error: Could not download checksums.txt, so ${filename} cannot be verified${NC}" >&2
        exit 1
    fi

    # Accept CRLF line endings and the "*" that marks binary mode
    expected=$(awk -v name="$filename" \
        '{sub(/\r$/, "", $2); sub(/^\*/, "", $2)} $2 == name {print $1; exit}' \
        "$tmp_dir/checksums.txt")
    if [ -z "$expected" ]; then
        echo -e "${RED}Error: checksums.txt has no entry for ${filename}${NC}" >&2
        exit 1
    fi

    if [ "$actual" != "$expected" ]; then
        echo -e "${RED}Error: Checksum mismatch for ${filename}${NC}" >&2
        echo -e "${RED}Expected ${expected}, got ${actual}${NC}" >&2
        exit 1
    fi
}

# Move the binary into place, using sudo only when the directory needs it
install_binary() {
    local source="$1" target="$2" platform="$3"

    if mkdir -p "$INSTALL_DIR" 2>/dev/null && [ -w "$INSTALL_DIR" ]; then
        mv "$source" "$target"
    elif [[ "$platform" != Windows_* ]] && command -v sudo >/dev/null 2>&1; then
        echo -e "${YELLOW}Installing to ${INSTALL_DIR} (requires sudo)...${NC}"
        sudo mkdir -p "$INSTALL_DIR" && sudo mv "$source" "$target"
    else
        echo -e "${RED}Error: Cannot write to ${INSTALL_DIR}. Set INSTALL_DIR to a writable directory.${NC}" >&2
        return 1
    fi
}

# Download and install
install_lnk() {
    local platform version binary installed_version

    echo -e "${BLUE}🔗 Installing lnk...${NC}"

    platform=$(detect_platform)
    version=$(get_version "$1")

    echo -e "${BLUE}Version: ${version}${NC}"
    echo -e "${BLUE}Platform: ${platform}${NC}"

    # Download URL
    local filename="lnk_${platform}.tar.gz"
    local release_url="https://github.com/${REPO}/releases/download/${version}"
    local url="${release_url}/${filename}"

    echo -e "${BLUE}Downloading ${url}...${NC}"

    # Global, because the EXIT trap runs after this function returns
    tmp_dir=$(mktemp -d)
    trap 'rm -rf "$tmp_dir"' EXIT

    # Download the binary
    if ! curl -fsSL "$url" -o "$tmp_dir/$filename"; then
        echo -e "${RED}Error: Failed to download ${url}${NC}" >&2
        echo -e "${YELLOW}Please check if the release exists at: https://github.com/${REPO}/releases/tag/${version}${NC}" >&2
        echo -e "${YELLOW}Available releases: https://github.com/${REPO}/releases${NC}" >&2
        exit 1
    fi

    verify_checksum "$filename" "${release_url}/checksums.txt"

    # Extract the binary
    if ! tar -xzf "$tmp_dir/$filename" -C "$tmp_dir"; then
        echo -e "${RED}Error: Failed to extract ${filename}${NC}" >&2
        exit 1
    fi

    binary="$BINARY_NAME"
    if [ ! -f "$tmp_dir/$binary" ] && [ -f "$tmp_dir/${BINARY_NAME}.exe" ]; then
        binary="${BINARY_NAME}.exe"
    fi
    if [ ! -f "$tmp_dir/$binary" ]; then
        echo -e "${RED}Error: Archive did not contain ${BINARY_NAME}${NC}" >&2
        exit 1
    fi

    # Make binary executable
    chmod +x "$tmp_dir/$binary"

    if ! install_binary "$tmp_dir/$binary" "$INSTALL_DIR/$binary" "$platform"; then
        echo -e "${RED}Error: Failed to install binary${NC}" >&2
        exit 1
    fi

    if ! installed_version=$("$INSTALL_DIR/$binary" --version); then
        echo -e "${RED}Error: ${INSTALL_DIR}/${binary} was installed but cannot run${NC}" >&2
        exit 1
    fi

    echo -e "${GREEN}✅ lnk installed successfully!${NC}"
    echo -e "${GREEN}Installed version: ${installed_version}${NC}"
    echo -e "${GREEN}Run 'lnk --help' to get started.${NC}"
}

# Check if running with --help
if [ "$1" = "--help" ] || [ "$1" = "-h" ]; then
    echo "Lnk installer script"
    echo ""
    echo "Usage:"
    echo "  curl -sSL https://raw.githubusercontent.com/yarlson/lnk/main/install.sh | bash"
    echo "  curl -sSL https://raw.githubusercontent.com/yarlson/lnk/main/install.sh | bash -s v0.0.1"
    echo "  curl -sSL https://raw.githubusercontent.com/yarlson/lnk/main/install.sh | LNK_VERSION=v0.0.1 bash"
    echo ""
    echo "This script will:"
    echo "  1. Detect your OS and architecture"
    echo "  2. Auto-detect the latest release by following GitHub redirects"
    echo "  3. Download the release and verify its checksum"
    echo "  4. Install to /usr/local/bin (uses sudo only if it is not writable)"
    echo ""
    echo "Environment variables:"
    echo "  LNK_VERSION - Specify version to install (e.g., v0.0.1)"
    echo "  INSTALL_DIR - Specify the target directory (default: /usr/local/bin)"
    echo ""
    echo "Manual installation: https://github.com/yarlson/lnk/releases"
    exit 0
fi

# Run the installer
install_lnk "$1"
