# Run inside a private D-Bus session and an Xvfb display.
set -eu
scratch=$(mktemp -d)
export XDG_DATA_HOME="$scratch/data" XDG_CONFIG_HOME="$scratch/config" XDG_CACHE_HOME="$scratch/cache"
app=target/debug/opcore-oneclick
"$app" > "$scratch/first.log" 2>&1 &
first=$!
cleanup() {
  kill "$first" 2>/dev/null || true
  wait "$first" 2>/dev/null || true
  cat "$scratch/first.log"
  rm -rf -- "$scratch"
}
trap cleanup EXIT
timeout 45s xdotool search --sync --onlyvisible --name '^OpCore-OneClick$' > "$scratch/windows"
[ "$(wc -l < "$scratch/windows")" -eq 1 ]
timeout 20s "$app"
kill -0 "$first"
xdotool search --onlyvisible --name '^OpCore-OneClick$' > "$scratch/after"
cmp "$scratch/windows" "$scratch/after"
