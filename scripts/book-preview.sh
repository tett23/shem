#!/bin/sh
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
WASM_PATH=${SHEM_WASM:-"$ROOT/target/wasm32-unknown-unknown/release/shem.wasm"}
PORT=${PORT:-8080}

if [ ! -f "$WASM_PATH" ]; then
  echo "shem.wasm not found at $WASM_PATH (set SHEM_WASM or build wasm32-unknown-unknown release)." >&2
  exit 1
fi

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

BUNDLE_JS="$TMP_DIR/book-preview.js"
deno bundle --platform browser --output "$BUNDLE_JS" "$ROOT/wasm/book-preview.ts"

exec deno eval --allow-net=127.0.0.1 --allow-read="$ROOT/wasm,$TMP_DIR,$(dirname -- "$WASM_PATH")" '
const htmlPath = Deno.args[0];
const jsPath = Deno.args[1];
const wasmPath = Deno.args[2];
const port = Number(Deno.args[3]);

Deno.serve({ hostname: "127.0.0.1", port }, async (req) => {
  const path = new URL(req.url).pathname;
  if (path === "/" || path === "/book-preview.html") {
    return new Response(await Deno.readFile(htmlPath), {
      headers: { "content-type": "text/html; charset=utf-8" },
    });
  }
  if (path === "/book-preview.js") {
    return new Response(await Deno.readFile(jsPath), {
      headers: { "content-type": "application/javascript; charset=utf-8" },
    });
  }
  if (path === "/shem.wasm") {
    return new Response(await Deno.readFile(wasmPath), {
      headers: { "content-type": "application/wasm" },
    });
  }
  return new Response("Not Found", { status: 404 });
});
' "$ROOT/wasm/book-preview.html" "$BUNDLE_JS" "$WASM_PATH" "$PORT"
