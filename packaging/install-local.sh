#!/usr/bin/env bash
set -euo pipefail

if (( $# > 1 )); then
    printf 'Usage: %s [path-to-built-binary]\n' "$0" >&2
    exit 2
fi

source_binary=""
if (( $# == 1 )); then
    source_binary="$(realpath -- "$1")"
    if [[ ! -f "$source_binary" || ! -x "$source_binary" ]]; then
        printf 'Executable not found: %s\n' "$source_binary" >&2
        exit 1
    fi
fi

project_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd -- "$project_dir"

binary_name="local-ai-agent"
if [[ -z "$source_binary" ]]; then
    cargo build --locked --release
    cargo_target="$(cargo metadata --locked --no-deps --format-version 1 |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
    source_binary="$cargo_target/release/$binary_name"
fi

user_data_dir="${LUMINA_INSTALL_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}}"
binary_dir="${LUMINA_INSTALL_BIN_DIR:-$HOME/.local/bin}"
binary_path="$(realpath -m -- "$binary_dir/$binary_name")"
desktop_dir="$user_data_dir/applications"
icon_dir="$user_data_dir/icons/hicolor/128x128/apps"
app_id="io.github.AldenGerald.Lumina"
install -Dm755 "$source_binary" "$binary_path"
install -Dm644 "packaging/$app_id.png" "$icon_dir/$app_id.png"
mkdir -p -- "$desktop_dir"

# The desktop launcher uses an absolute executable path because desktop PATH can differ.
python3 - "$binary_path" "$desktop_dir/$app_id.desktop" "packaging/$app_id.desktop" <<'PY'
import sys
from pathlib import Path

binary, output, template = sys.argv[1:]
escaped = binary.replace("\\", "\\\\").replace('"', '\\"').replace("$", "\\$").replace("`", "\\`")
escaped = escaped.replace("%", "%%").replace("\\", "\\\\")
source = Path(template).read_text()
Path(output).write_text(source.replace("Exec=local-ai-agent\n", f'Exec="{escaped}"\n'))
PY

printf 'Installed local AI Agent at %s\n' "$binary_path"
