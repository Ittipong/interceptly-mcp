#!/bin/sh
# Renders site/og/og.html to docs/og-image.png (1200x630) with headless Chrome.
# Usage: sh site/og/render.sh   (macOS; set CHROME to use another Chrome binary)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
chrome=${CHROME:-"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"}
"$chrome" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
  --window-size=1200,630 --virtual-time-budget=5000 \
  --screenshot="$here/../../docs/og-image.png" "file://$here/og.html"
