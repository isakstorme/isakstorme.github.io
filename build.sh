#!/usr/bin/env bash
# Builds the whole site into _site/, exactly as GitHub does when publishing
# (.github/workflows/pages.yml runs this script too).
#
#   ./build.sh                  build into _site/
#   ./build.sh --serve [port]   build, then serve it at http://localhost:8000/
#
# Needs Rust (https://rustup.rs) for the engine, and Python 3 for --serve.
set -euo pipefail
cd "$(dirname "$0")"

engine/build.sh
rm -rf _site
mkdir _site
cp -r index.html assets play _site/
echo "Site built in _site/"

if [[ ${1:-} == --serve ]]; then
    port=${2:-8000}
    echo "Serving at http://localhost:$port/ (Ctrl-C to stop)"
    exec python3 -m http.server "$port" --bind 127.0.0.1 --directory _site
fi
