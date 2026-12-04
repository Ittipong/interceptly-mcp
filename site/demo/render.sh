#!/bin/sh
# Renders site/demo/clip.html to docs/demo.mp4 and docs/demo.gif, frame by frame
# with headless Chrome. Needs the app frames app0.png..app5.png in FRAMES (made with
# `cargo run -p interceptly --example screenshot` from site/demo/scene*.json).
# Usage: FRAMES=/path/to/frames sh site/demo/render.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
docs="$here/../../docs"
chrome=${CHROME:-"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"}
work=$(mktemp -d)
cp "$here/clip.html" "$FRAMES"/app*.png "$work/"
fps=10
i=0
t=0
while [ $t -le 16000 ]; do
  f=$(printf "%s/f%04d.png" "$work" $i)
  "$chrome" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
    --window-size=1600,900 --screenshot="$f" "file://$work/clip.html?t=$t" >/dev/null 2>&1 &
  i=$((i + 1))
  t=$((t + 1000 / fps))
  [ $((i % ${PAR:-8})) -eq 0 ] && wait
done
wait
ffmpeg -y -loglevel error -framerate $fps -i "$work/f%04d.png" -c:v libx264 -pix_fmt yuv420p -crf 23 \
  -movflags +faststart "$docs/demo.mp4"
ffmpeg -y -loglevel error -i "$docs/demo.mp4" -vf "fps=8,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=bayer" \
  "$docs/demo.gif"
rm -rf "$work"
ls -la "$docs/demo.mp4" "$docs/demo.gif"
