#!/bin/sh

set -eu

if [ "$#" -ne 1 ]; then
    echo "usage: $0 <target-triple>" >&2
    exit 2
fi

target=$1
case "$target" in
    aarch64-apple-darwin | x86_64-apple-darwin | aarch64-unknown-linux-gnu | x86_64-unknown-linux-gnu)
        ;;
    *)
        echo "unsupported release target: $target" >&2
        exit 2
        ;;
esac

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
dist_dir="$repo_root/dist"
package_name="aer-$target"
package_dir="$dist_dir/$package_name"
binary_dir="$repo_root/target/$target/release"

if [ -e "$package_dir" ] || [ -e "$dist_dir/$package_name.tar.gz" ]; then
    echo "release package already exists for $target" >&2
    exit 1
fi

if [ ! -x "$binary_dir/aer" ]; then
    echo "missing release binary: $binary_dir/aer" >&2
    exit 1
fi

mkdir -p "$package_dir"
install -m 755 "$binary_dir/aer" "$package_dir/aer"
cp "$repo_root/LICENSE" "$package_dir/LICENSE"
cp "$repo_root/README.md" "$package_dir/README.md"

case "$target" in
    *-unknown-linux-gnu)
        if [ ! -x "$binary_dir/codex-linux-sandbox" ]; then
            echo "missing Linux sandbox helper: $binary_dir/codex-linux-sandbox" >&2
            exit 1
        fi
        install -m 755 \
            "$binary_dir/codex-linux-sandbox" \
            "$package_dir/codex-linux-sandbox"
        ;;
esac

tar -C "$dist_dir" -czf "$dist_dir/$package_name.tar.gz" "$package_name"
echo "$dist_dir/$package_name.tar.gz"
