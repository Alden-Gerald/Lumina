#!/usr/bin/env bash
set -euo pipefail

if (( EUID == 0 )); then
    printf 'Run this command from your regular Fedora user account.\n' >&2
    exit 1
fi

for command in podman systemctl python3 curl; do
    if ! command -v "$command" >/dev/null; then
        printf 'Required command unavailable: %s\n' "$command" >&2
        exit 1
    fi
done

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}"
service_id="local-ai-agent-searxng"
app_dir="$config_dir/local-ai-agent"
quadlet_dir="$config_dir/containers/systemd"

install -d -m700 "$app_dir" "$app_dir/searxng"
mkdir -p -- "$quadlet_dir"

if [[ ! -e "$app_dir/searxng/settings.yml" ]]; then
    install -m600 "$script_dir/searxng/settings.yml" "$app_dir/searxng/settings.yml"
fi
if [[ ! -e "$app_dir/searxng.env" ]]; then
    (
        umask 077
        printf 'SEARXNG_SECRET=%s\n' "$(python3 -c 'import secrets; print(secrets.token_hex(32))')" > "$app_dir/searxng.env"
    )
fi
install -m644 "$script_dir/searxng/$service_id.container" "$quadlet_dir/$service_id.container"

systemctl --user daemon-reload
systemctl --user restart "$service_id.service"
for (( attempt=0; attempt<30; attempt++ )); do
    if curl --fail --silent --max-time 2 http://127.0.0.1:8080/healthz >/dev/null; then
        printf 'SearXNG is ready at http://127.0.0.1:8080/\n'
        exit 0
    fi
    sleep 1
done
printf 'SearXNG did not become healthy. See journalctl --user -u %s.service\n' "$service_id" >&2
exit 1
