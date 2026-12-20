#!/usr/bin/env bash
set -euo pipefail
home_dir="${AEGIS_HOME:-$HOME/.aegis}"
if [ -x "$home_dir/venv/bin/aegis" ]; then
  exec "$home_dir/venv/bin/aegis" serve
fi
exec python3 -m aegis serve
