#!/bin/sh

set -eu

repository=${AER_REPOSITORY:-yorkart/aer}
version=latest
install_dir=${AER_INSTALL_DIR:-"$HOME/.local/bin"}
tmp_dir=

usage() {
    cat <<'EOF'
Install AER from GitHub Releases.

Usage:
  install.sh [--version VERSION] [--install-dir DIRECTORY]

Environment:
  AER_REPOSITORY   GitHub owner/repository (default: yorkart/aer)
  AER_INSTALL_DIR  Installation directory (default: ~/.local/bin)
EOF
}

fail() {
    echo "aer installer: $*" >&2
    exit 1
}

cleanup() {
    if [ -n "$tmp_dir" ] && [ -d "$tmp_dir" ]; then
        rm -rf -- "$tmp_dir"
    fi
}

download() {
    url=$1
    destination=$2
    if command -v curl >/dev/null 2>&1; then
        curl --fail --location --silent --show-error "$url" --output "$destination"
    elif command -v wget >/dev/null 2>&1; then
        wget --quiet "$url" --output-document="$destination"
    else
        fail "curl or wget is required"
    fi
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || fail "--version requires a value"
            version=$2
            shift 2
            ;;
        --install-dir)
            [ "$#" -ge 2 ] || fail "--install-dir requires a value"
            install_dir=$2
            shift 2
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            fail "unknown option: $1"
            ;;
    esac
done

case "$repository" in
    */*)
        repository_owner=${repository%%/*}
        repository_name=${repository#*/}
        [ -n "$repository_owner" ] && [ -n "$repository_name" ] \
            && [ "$repository_name" = "${repository_name#*/}" ] \
            || fail "AER_REPOSITORY must use the owner/repository form"
        ;;
    *) fail "AER_REPOSITORY must use the owner/repository form" ;;
esac

case "$version" in
    latest) release_path=latest/download ;;
    *)
        version=${version#v}
        case "$version" in
            '' | *[!0-9A-Za-z.-]*) fail "invalid version: $version" ;;
        esac
        release_path="download/v$version"
        ;;
esac

case "$(uname -s)" in
    Darwin) operating_system=apple-darwin ;;
    Linux) operating_system=unknown-linux-gnu ;;
    *) fail "unsupported operating system: $(uname -s)" ;;
esac

case "$(uname -m)" in
    x86_64 | amd64) architecture=x86_64 ;;
    arm64 | aarch64) architecture=aarch64 ;;
    *) fail "unsupported CPU architecture: $(uname -m)" ;;
esac

target="$architecture-$operating_system"
asset="aer-$target.tar.gz"
base_url="https://github.com/$repository/releases/$release_path"

tmp_dir=$(mktemp -d 2>/dev/null || mktemp -d -t aer-install) \
    || fail "could not create a temporary directory"
trap cleanup 0
trap 'exit 1' 1 2 3 15

archive="$tmp_dir/$asset"
checksums="$tmp_dir/SHA256SUMS"
extract_dir="$tmp_dir/extract"

echo "Downloading $asset..."
download "$base_url/$asset" "$archive"
download "$base_url/SHA256SUMS" "$checksums"

expected_checksum=$(awk -v file="$asset" '
    $2 == file || $2 == "*" file { print $1; exit }
' "$checksums")
[ -n "$expected_checksum" ] || fail "SHA256SUMS does not contain $asset"

if command -v sha256sum >/dev/null 2>&1; then
    actual_checksum=$(sha256sum "$archive" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
    actual_checksum=$(shasum -a 256 "$archive" | awk '{print $1}')
else
    fail "sha256sum or shasum is required to verify the download"
fi

[ "$actual_checksum" = "$expected_checksum" ] \
    || fail "checksum verification failed for $asset"

mkdir -p "$extract_dir"
tar -xzf "$archive" -C "$extract_dir"
package_dir="$extract_dir/aer-$target"
[ -x "$package_dir/aer" ] || fail "the release archive does not contain aer"

mkdir -p "$install_dir"
install -m 755 "$package_dir/aer" "$install_dir/aer"

case "$operating_system" in
    unknown-linux-gnu)
        [ -x "$package_dir/codex-linux-sandbox" ] \
            || fail "the Linux release archive does not contain codex-linux-sandbox"
        install -m 755 \
            "$package_dir/codex-linux-sandbox" \
            "$install_dir/codex-linux-sandbox"
        if ! command -v bwrap >/dev/null 2>&1; then
            echo "Warning: bubblewrap (bwrap) is required for Linux sandboxed execution." >&2
            echo "Install the bubblewrap package with your system package manager." >&2
        fi
        ;;
esac

installed_version=$("$install_dir/aer" --version)
echo "Installed $installed_version to $install_dir"

case ":${PATH:-}:" in
    *:"$install_dir":*) ;;
    *)
        echo "Add $install_dir to PATH before invoking aer from another shell."
        ;;
esac
