#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

tmp=$(mktemp)
trap 'rm -f "$tmp"' 0
cargo about generate about.hbs --locked --fail -o "$tmp"
python3 - "$tmp" licenses/THIRD_PARTY_LICENSES.html <<'PY'
from pathlib import Path
import sys

source, destination = map(Path, sys.argv[1:])
lines = source.read_text().splitlines()
destination.write_text("\n".join(line.rstrip(" \t\r") for line in lines) + "\n")
PY
